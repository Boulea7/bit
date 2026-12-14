use bit_core::redact::{redact_magnet, redact_string, redact_url};
use bit_core::release;
use bit_core::{BitError, Result, RssFeed, RssItem, RssRule};
use chrono::{DateTime, Utc};
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssMatchResult {
    pub rule: String,
    pub feed: String,
    pub item: RssItem,
    pub added: bool,
    pub dry_run: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

pub struct RssManager {
    history_path: PathBuf,
    http: reqwest::Client,
    seen: HashMap<String, i64>,
}

impl RssManager {
    pub fn new(history_path: PathBuf) -> Self {
        let seen = fs::read(&history_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("bit/0.2")
            .build()
            .unwrap_or_default();
        Self {
            history_path,
            http,
            seen,
        }
    }

    pub async fn fetch_feed(&self, feed: &RssFeed) -> Result<Vec<RssItem>> {
        let resp = self
            .http
            .get(&feed.url)
            .send()
            .await
            .map_err(|e| BitError::backend(format!("fetch RSS {}: {e}", feed.name)))?;
        if !resp.status().is_success() {
            return Err(BitError::backend(format!(
                "RSS {} HTTP {}",
                feed.name,
                resp.status().as_u16()
            )));
        }
        let xml = resp.text().await.unwrap_or_default();
        parse_feed_xml(&feed.name, &xml)
    }

    pub async fn run_rules<F, Fut>(
        &mut self,
        feeds: &[RssFeed],
        rules: &[RssRule],
        dry_run: bool,
        mut enqueue: F,
    ) -> Result<Vec<RssMatchResult>>
    where
        F: FnMut(RssRule, RssItem) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let mut results = Vec::new();
        for feed in feeds {
            if !feed.enabled {
                continue;
            }
            let items = self.fetch_feed(feed).await?;
            for item in items {
                for rule in rules {
                    if !match_rule(rule, &item) {
                        continue;
                    }
                    let key = format!("{}::{}", rule.name, item.id);
                    if self.seen.contains_key(&key) {
                        continue;
                    }
                    let mut mr = RssMatchResult {
                        rule: rule.name.clone(),
                        feed: feed.name.clone(),
                        item: redact_item(item.clone()),
                        added: false,
                        dry_run,
                        error: String::new(),
                    };
                    if !dry_run {
                        match enqueue(rule.clone(), item.clone()).await {
                            Ok(()) => {
                                mr.added = true;
                                self.seen.insert(key, Utc::now().timestamp());
                            }
                            Err(e) => {
                                mr.error = redact_string(&e.message);
                            }
                        }
                    }
                    results.push(mr);
                }
            }
        }
        if !dry_run {
            self.save_history();
        }
        Ok(results)
    }

    fn save_history(&self) {
        if let Some(p) = self.history_path.parent() {
            let _ = fs::create_dir_all(p);
        }
        if let Ok(b) = serde_json::to_vec_pretty(&self.seen) {
            let _ = fs::write(&self.history_path, b);
        }
    }
}

pub fn parse_feed_xml(feed_name: &str, xml: &str) -> Result<Vec<RssItem>> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut cur: Option<RssItem> = None;
    let mut tag = String::new();
    let mut text_buf = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let local = name.rsplit(':').next().unwrap_or(&name).to_string();
                if local == "item" || local == "entry" {
                    cur = Some(RssItem {
                        feed: feed_name.to_string(),
                        id: String::new(),
                        title: String::new(),
                        link: String::new(),
                        torrent_url: String::new(),
                        magnet_uri: String::new(),
                        size: 0,
                        published_at: None,
                        category: String::new(),
                        is_read: false,
                    });
                } else if let Some(item) = cur.as_mut() {
                    if local == "enclosure" || local == "link" {
                        extract_link_attrs(item, &e);
                    }
                    tag = local;
                    text_buf.clear();
                }
            }
            Ok(Event::Empty(e)) => {
                if let Some(item) = cur.as_mut() {
                    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    let local = name.rsplit(':').next().unwrap_or(&name);
                    if local == "enclosure" || local == "link" {
                        extract_link_attrs(item, &e);
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if cur.is_some() && !tag.is_empty() {
                    text_buf.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::CData(e)) => {
                if cur.is_some() && !tag.is_empty() {
                    text_buf.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if cur.is_some() && !tag.is_empty() {
                    if let Ok(Some(ch)) = e.resolve_char_ref() {
                        text_buf.push(ch);
                    } else if let Ok(name) = e.decode() {
                        match name.as_ref() {
                            "amp" => text_buf.push('&'),
                            "lt" => text_buf.push('<'),
                            "gt" => text_buf.push('>'),
                            "quot" => text_buf.push('"'),
                            "apos" => text_buf.push('\''),
                            other => {
                                text_buf.push('&');
                                text_buf.push_str(other);
                                text_buf.push(';');
                            }
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let local = name.rsplit(':').next().unwrap_or(&name);
                if local == "item" || local == "entry" {
                    if let Some(mut item) = cur.take() {
                        if item.id.is_empty() {
                            item.id = if !item.link.is_empty() {
                                item.link.clone()
                            } else {
                                item.title.clone()
                            };
                        }
                        out.push(item);
                    }
                } else if let Some(item) = cur.as_mut() {
                    let txt = text_buf.trim().to_string();
                    if !txt.is_empty() {
                        match tag.as_str() {
                            "title" => item.title = txt,
                            "guid" | "id" => item.id = txt,
                            "link" => {
                                item.link = txt.clone();
                                if txt.to_ascii_lowercase().starts_with("magnet:?") {
                                    item.magnet_uri = txt;
                                } else if item.torrent_url.is_empty() {
                                    item.torrent_url = txt;
                                }
                            }
                            "category" => item.category = txt,
                            "pubDate" | "updated" => {
                                if let Ok(d) = DateTime::parse_from_rfc2822(&txt) {
                                    item.published_at = Some(d.with_timezone(&Utc));
                                } else if let Ok(d) = DateTime::parse_from_rfc3339(&txt) {
                                    item.published_at = Some(d.with_timezone(&Utc));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                tag.clear();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(BitError::backend(format!("RSS XML parse error: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn extract_link_attrs(item: &mut RssItem, e: &quick_xml::events::BytesStart<'_>) {
    for a in e.attributes().flatten() {
        let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let v = String::from_utf8_lossy(&a.value).into_owned();
        if k == "url" || k == "href" {
            if item.link.is_empty() {
                item.link = v.clone();
            }
            if v.to_ascii_lowercase().starts_with("magnet:?") {
                item.magnet_uri = v;
            } else {
                item.torrent_url = v;
            }
        } else if k == "length" && item.size == 0 {
            item.size = v.parse().unwrap_or(0);
        }
    }
}

pub fn match_rule(rule: &RssRule, item: &RssItem) -> bool {
    if !rule.enabled {
        return false;
    }
    if !rule.feeds.is_empty()
        && !rule
            .feeds
            .iter()
            .any(|f| f == "*" || f.eq_ignore_ascii_case(&item.feed))
    {
        return false;
    }

    let title = &item.title;
    if !rule.must_contain.is_empty() {
        if rule.use_regex {
            let Ok(re) = Regex::new(&format!("(?i){}", rule.must_contain)) else {
                return false;
            };
            if !re.is_match(title) {
                return false;
            }
        } else {
            let low = title.to_ascii_lowercase();
            if !rule
                .must_contain
                .split_whitespace()
                .all(|tok| low.contains(&tok.to_ascii_lowercase()))
            {
                return false;
            }
        }
    }

    if !rule.must_not_contain.is_empty() {
        if rule.use_regex {
            if let Ok(re) = Regex::new(&format!("(?i){}", rule.must_not_contain))
                && re.is_match(title)
            {
                return false;
            }
        } else {
            let low = title.to_ascii_lowercase();
            if rule
                .must_not_contain
                .split_whitespace()
                .any(|tok| low.contains(&tok.to_ascii_lowercase()))
            {
                return false;
            }
        }
    }

    if rule.min_size_bytes > 0 && item.size > 0 && item.size < rule.min_size_bytes {
        return false;
    }
    if rule.max_size_bytes > 0 && item.size > 0 && item.size > rule.max_size_bytes {
        return false;
    }
    if rule.freeleech_only {
        let hay = format!("{} {}", title, item.category).to_ascii_lowercase();
        if !hay.contains("free") {
            return false;
        }
    }
    !(!rule.episode_filter.is_empty() && !match_episode_filter(&rule.episode_filter, title))
}

fn match_episode_filter(filter: &str, title: &str) -> bool {
    let rel = release::parse(title);
    let (Some(season), Some(ep)) = (rel.season, rel.episode) else {
        return false;
    };
    let re = Regex::new(r"(?i)(?:S(\d+)E(\d+)(?:-(\d+))?|(\d+)x(\d+)(?:-(\d+))?)").unwrap();
    let Some(c) = re.captures(filter.trim()) else {
        return true;
    };
    let (fs, fmin, fmax) = if let Some(s) = c.get(1) {
        let s: u16 = s.as_str().parse().unwrap_or(0);
        let mn: u16 = c[2].parse().unwrap_or(0);
        let mx: u16 = c.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(mn);
        (s, mn, mx)
    } else {
        let s: u16 = c[4].parse().unwrap_or(0);
        let mn: u16 = c[5].parse().unwrap_or(0);
        let mx: u16 = c.get(6).and_then(|m| m.as_str().parse().ok()).unwrap_or(mn);
        (s, mn, mx)
    };
    season == fs && ep >= fmin && ep <= fmax
}

fn redact_item(mut it: RssItem) -> RssItem {
    it.link = redact_url(&it.link);
    it.torrent_url = redact_url(&it.torrent_url);
    it.magnet_uri = redact_magnet(&it.magnet_uri);
    it
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::get;
    use tempfile::tempdir;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn parses_rss_entities_matches_rules_and_deduplicates_history() {
        let app = Router::new().route(
            "/feed.xml",
            get(|| async {
                r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <item>
    <title><![CDATA[Show.Name.S02E05.2160p.WEB-DL.H265-GRP [FREE]]]></title>
    <guid>item-1</guid>
    <link>https://pt.example.org/dl.php?id=55&amp;passkey=0123456789abcdef0123456789abcdef</link>
  </item>
  <item>
    <title>Show.Name.S02E05.720p.CAM-BAD</title>
    <guid>item-2</guid>
    <link>https://pt.example.org/dl.php?id=56&amp;passkey=0123456789abcdef0123456789abcdef</link>
  </item>
</channel></rss>"#
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let tmp = tempdir().unwrap();
        let mut mgr = RssManager::new(tmp.path().join("rss_history.json"));
        let feeds = vec![RssFeed {
            name: "pt-feed".into(),
            url: format!("http://{addr}/feed.xml"),
            enabled: true,
            profile: None,
            uid: None,
            last_error: None,
        }];
        let rules = vec![RssRule {
            name: "uhd-show".into(),
            enabled: true,
            feeds: vec!["pt-feed".into()],
            must_contain: "2160p".into(),
            must_not_contain: "CAM".into(),
            use_regex: false,
            episode_filter: "S02E01-10".into(),
            smart_filter: false,
            min_size_bytes: 0,
            max_size_bytes: 0,
            freeleech_only: true,
            assigned_category: "tv".into(),
            tags: vec!["rss".into()],
            save_path: String::new(),
            target_profile: "pt-qb".into(),
            add_paused: false,
            ignore_days: 0,
        }];

        let mut added_urls = Vec::new();
        let first = mgr
            .run_rules(&feeds, &rules, false, |_rule, item| {
                let u = item.torrent_url.clone();
                added_urls.push(u);
                async { Ok(()) }
            })
            .await
            .unwrap();
        assert_eq!(first.len(), 1);
        assert!(first[0].added);
        assert!(added_urls[0].contains("passkey=0123456789abcdef"));
        // Returned RssMatchResult must have redacted passkey.
        assert!(!first[0].item.torrent_url.contains("0123456789abcdef"));

        // Second run must skip already-seen item via persisted history.
        let second = mgr
            .run_rules(&feeds, &rules, false, |_rule, _item| async { Ok(()) })
            .await
            .unwrap();
        assert!(second.is_empty());
    }
}
