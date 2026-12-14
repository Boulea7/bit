use bit_core::config::IndexerConfig;
use bit_core::redact::{redact_magnet, redact_string, redact_url};
use bit_core::release::{self, ScorePreferences};
use bit_core::{Backend, BitError, Result, SearchResult};
use chrono::{DateTime, Utc};
use futures::future::join_all;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchOptions {
    pub query: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub indexers: Vec<String>,
    #[serde(default)]
    pub prefer_resolution: Option<String>,
    #[serde(default)]
    pub prefer_source: Option<String>,
    #[serde(default)]
    pub prefer_codec: Option<String>,
    #[serde(default)]
    pub freeleech_only: bool,
    #[serde(default = "default_true")]
    pub freeleech_bonus: bool,
    #[serde(default)]
    pub min_seeders: u64,
    #[serde(default)]
    pub min_size_bytes: u64,
    #[serde(default)]
    pub max_size_bytes: u64,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default = "default_true")]
    pub redact_secrets: bool,
}

fn default_true() -> bool {
    true
}
fn default_limit() -> usize {
    25
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub total: usize,
    pub results: Vec<SearchResult>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub errors: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct CachedSearchHit {
    pub title: String,
    pub source_url: String,
    pub private: bool,
    pub indexer: String,
    pub created_at: Instant,
}

/// Thread-safe short-lived cache mapping opaque `search_result_id` to secret-bearing indexer URLs.
#[derive(Default)]
pub struct SearchCache {
    inner: Mutex<(u64, HashMap<String, CachedSearchHit>)>,
}

impl SearchCache {
    pub fn store(&self, hit: CachedSearchHit) -> String {
        let mut g = self.inner.lock().unwrap();
        let cutoff = Instant::now() - Duration::from_secs(1800);
        g.1.retain(|_, v| v.created_at >= cutoff);
        g.0 += 1;
        let id = format!("sr_{}", g.0);
        g.1.insert(id.clone(), hit);
        id
    }

    pub fn lookup(&self, id: &str) -> Option<CachedSearchHit> {
        self.inner.lock().unwrap().1.get(id).cloned()
    }
}

pub struct SearchAggregator {
    http: reqwest::Client,
    indexers: Vec<IndexerConfig>,
    remote_backends: Vec<Arc<dyn Backend>>,
}

impl SearchAggregator {
    pub fn new(indexers: Vec<IndexerConfig>, remote_backends: Vec<Arc<dyn Backend>>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("bit/0.2")
            .build()
            .unwrap_or_default();
        Self {
            http,
            indexers,
            remote_backends,
        }
    }

    pub async fn search(
        &self,
        opts: &SearchOptions,
        cache: Option<&SearchCache>,
    ) -> Result<SearchResponse> {
        if opts.query.trim().is_empty() {
            return Err(BitError::invalid_input("search query is required"));
        }
        let limit = if opts.limit == 0 { 25 } else { opts.limit };

        let mut tasks = Vec::new();
        for idx in &self.indexers {
            if !idx.enabled {
                continue;
            }
            if !opts.indexers.is_empty()
                && !opts
                    .indexers
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&idx.name))
            {
                continue;
            }
            let http = self.http.clone();
            let idx_c = idx.clone();
            let q = opts.query.clone();
            let cat = opts.category.clone();
            tasks.push(tokio::spawn(async move {
                let name = idx_c.name.clone();
                let res = match idx_c.kind.to_ascii_lowercase().as_str() {
                    "torznab" | "newznab" | "jackett" => {
                        search_torznab(&http, &idx_c, &q, &cat).await
                    }
                    "prowlarr" => search_prowlarr(&http, &idx_c, &q).await,
                    "torrentcsv" => search_torrentcsv(&http, &idx_c, &q, limit).await,
                    "bitmagnet" => search_bitmagnet(&http, &idx_c, &q, limit).await,
                    "nyaa" => search_nyaa_rss(&http, &idx_c, &q).await,
                    _ => Ok(Vec::new()),
                };
                (name, res)
            }));
        }

        for rb in &self.remote_backends {
            let b = rb.clone();
            let q = opts.query.clone();
            let cat = opts.category.clone();
            tasks.push(tokio::spawn(async move {
                let name = format!("qb-plugins:{}", b.name());
                let res = b.search_remote(&q, &cat, limit).await;
                (name, res)
            }));
        }

        let mut raw_hits = Vec::new();
        let mut errors = HashMap::new();
        for (name, res) in join_all(tasks).await.into_iter().flatten() {
            match res {
                Ok(hits) => raw_hits.extend(hits),
                Err(e) => {
                    errors.insert(name, redact_string(&e.message));
                }
            }
        }

        // Deduplicate by lowercase InfoHash while preferring higher seeders or freeleech.
        let mut by_hash: HashMap<String, SearchResult> = HashMap::new();
        let mut no_hash = Vec::new();
        for h in raw_hits {
            if h.info_hash.is_empty() {
                no_hash.push(h);
                continue;
            }
            let key = h.info_hash.to_ascii_lowercase();
            let replace = match by_hash.get(&key) {
                None => true,
                Some(ex) => h.seeders > ex.seeders || (h.freeleech && !ex.freeleech),
            };
            if replace {
                by_hash.insert(key, h);
            }
        }

        let prefs = ScorePreferences {
            prefer_resolution: opts.prefer_resolution.clone(),
            prefer_source: opts.prefer_source.clone(),
            prefer_codec: opts.prefer_codec.clone(),
            freeleech_bonus: opts.freeleech_bonus,
            min_seeders: opts.min_seeders,
        };

        let mut merged: Vec<SearchResult> = by_hash
            .into_values()
            .chain(no_hash)
            .filter_map(|mut h| {
                h.release = Some(release::parse(&h.title));
                if opts.min_seeders > 0 && h.seeders < opts.min_seeders {
                    return None;
                }
                if opts.freeleech_only && !h.freeleech {
                    return None;
                }
                if opts.min_size_bytes > 0 && h.size > 0 && h.size < opts.min_size_bytes {
                    return None;
                }
                if opts.max_size_bytes > 0 && h.size > 0 && h.size > opts.max_size_bytes {
                    return None;
                }
                let (sc, reasons) = release::score(&mut h, &prefs);
                h.score = sc;
                h.score_reasons = reasons;
                Some(h)
            })
            .collect();

        merged.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.seeders.cmp(&a.seeders))
        });

        let total = merged.len();
        merged.truncate(limit);

        for h in &mut merged {
            if let Some(c) = cache {
                let raw_src = if !h.magnet_uri.is_empty() {
                    h.magnet_uri.clone()
                } else {
                    h.download_url.clone()
                };
                if !raw_src.is_empty() {
                    let rid = c.store(CachedSearchHit {
                        title: h.title.clone(),
                        source_url: raw_src,
                        private: h.private,
                        indexer: h.indexer.clone(),
                        created_at: Instant::now(),
                    });
                    h.search_result_id = Some(rid);
                }
            }
            if opts.redact_secrets {
                h.magnet_uri = redact_magnet(&h.magnet_uri);
                h.download_url = redact_url(&h.download_url);
                h.details_url = redact_url(&h.details_url);
            }
        }

        Ok(SearchResponse {
            query: opts.query.clone(),
            total,
            results: merged,
            errors,
        })
    }
}

async fn search_torznab(
    http: &reqwest::Client,
    idx: &IndexerConfig,
    query: &str,
    category: &str,
) -> Result<Vec<SearchResult>> {
    let mut u = Url::parse(&idx.url).map_err(|e| BitError::invalid_input(e.to_string()))?;
    {
        let mut qp = u.query_pairs_mut();
        qp.append_pair("t", "search").append_pair("q", query);
        if !category.is_empty() && !category.eq_ignore_ascii_case("all") {
            qp.append_pair("cat", category);
        }
        if !idx.api_key.is_empty() {
            qp.append_pair("apikey", &idx.api_key);
        }
    }
    let resp = http
        .get(u)
        .send()
        .await
        .map_err(|e| BitError::backend(format!("torznab {}: {e}", idx.name)))?;
    if !resp.status().is_success() {
        return Err(BitError::backend(format!(
            "torznab {} HTTP {}",
            idx.name,
            resp.status().as_u16()
        )));
    }
    let xml = resp.text().await.unwrap_or_default();
    parse_torznab_xml(&xml, &idx.name, idx.private)
}

fn parse_torznab_xml(xml: &str, indexer: &str, private: bool) -> Result<Vec<SearchResult>> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut results = Vec::new();
    let mut cur: Option<SearchResult> = None;
    let mut tag = String::new();
    let mut text_buf = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = local_name(e.name().as_ref());
                if local == "item" {
                    cur = Some(SearchResult {
                        search_result_id: None,
                        title: String::new(),
                        indexer: indexer.to_string(),
                        source_type: "torznab".into(),
                        info_hash: String::new(),
                        magnet_uri: String::new(),
                        download_url: String::new(),
                        details_url: String::new(),
                        size: 0,
                        seeders: 0,
                        leechers: 0,
                        category: String::new(),
                        published_at: None,
                        freeleech: false,
                        download_factor: 1.0,
                        upload_factor: 1.0,
                        private,
                        release: None,
                        score: 0.0,
                        score_reasons: Vec::new(),
                    });
                } else if let Some(item) = cur.as_mut() {
                    if local == "enclosure" {
                        apply_enclosure_attrs(item, &e);
                    } else if local == "attr" {
                        apply_torznab_attr(item, &e);
                    }
                    tag = local;
                    text_buf.clear();
                }
            }
            Ok(Event::Empty(e)) => {
                if let Some(item) = cur.as_mut() {
                    let local = local_name(e.name().as_ref());
                    if local == "enclosure" {
                        apply_enclosure_attrs(item, &e);
                    } else if local == "attr" {
                        apply_torznab_attr(item, &e);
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
                    push_xml_ref(&mut text_buf, &e);
                }
            }
            Ok(Event::End(e)) => {
                let local = local_name(e.name().as_ref());
                if local == "item" {
                    if let Some(mut item) = cur.take() {
                        if item.info_hash.is_empty()
                            && !item.magnet_uri.is_empty()
                            && let Ok(m) = bit_core::torrentmeta::parse_magnet(&item.magnet_uri)
                        {
                            item.info_hash = m.info_hash_v1;
                        }
                        results.push(item);
                    }
                } else if let Some(item) = cur.as_mut() {
                    let txt = text_buf.trim().to_string();
                    if !txt.is_empty() {
                        match tag.as_str() {
                            "title" => item.title = txt,
                            "link" => {
                                if txt.to_ascii_lowercase().starts_with("magnet:?") {
                                    item.magnet_uri = txt;
                                } else if item.download_url.is_empty() {
                                    item.download_url = txt;
                                }
                            }
                            "comments" | "guid" => {
                                if item.details_url.is_empty() {
                                    item.details_url = txt;
                                }
                            }
                            "size" => {
                                if let Ok(v) = txt.parse::<u64>() {
                                    item.size = v;
                                }
                            }
                            "category" => item.category = txt,
                            "pubDate" => {
                                if let Ok(dt) = DateTime::parse_from_rfc2822(&txt) {
                                    item.published_at = Some(dt.with_timezone(&Utc));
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
            Err(e) => return Err(BitError::backend(format!("torznab XML error: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Ok(results)
}

fn push_xml_ref(buf: &mut String, e: &quick_xml::events::BytesRef<'_>) {
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        buf.push(ch);
        return;
    }
    if let Ok(name) = e.decode() {
        match name.as_ref() {
            "amp" => buf.push('&'),
            "lt" => buf.push('<'),
            "gt" => buf.push('>'),
            "quot" => buf.push('"'),
            "apos" => buf.push('\''),
            other => {
                buf.push('&');
                buf.push_str(other);
                buf.push(';');
            }
        }
    }
}

fn apply_enclosure_attrs(item: &mut SearchResult, e: &quick_xml::events::BytesStart<'_>) {
    for a in e.attributes().flatten() {
        let k = local_name(a.key.as_ref());
        let v = String::from_utf8_lossy(&a.value).into_owned();
        if k == "url" {
            if v.to_ascii_lowercase().starts_with("magnet:?") {
                item.magnet_uri = v;
            } else {
                item.download_url = v;
            }
        } else if k == "length" && item.size == 0 {
            item.size = v.parse().unwrap_or(0);
        }
    }
}

fn apply_torznab_attr(item: &mut SearchResult, e: &quick_xml::events::BytesStart<'_>) {
    let mut name = String::new();
    let mut val = String::new();
    for a in e.attributes().flatten() {
        let k = local_name(a.key.as_ref());
        let v = String::from_utf8_lossy(&a.value).into_owned();
        if k == "name" {
            name = v.to_ascii_lowercase();
        } else if k == "value" {
            val = v;
        }
    }
    match name.as_str() {
        "seeders" => item.seeders = val.parse().unwrap_or(0),
        "leechers" => item.leechers = val.parse().unwrap_or(0),
        "peers" => {
            let peers: u64 = val.parse().unwrap_or(0);
            if peers > item.seeders {
                item.leechers = peers - item.seeders;
            }
        }
        "infohash" => item.info_hash = val.trim().to_ascii_lowercase(),
        "magneturl" => {
            if !val.is_empty() {
                item.magnet_uri = val;
            }
        }
        "size" => {
            if let Ok(sz) = val.parse::<u64>()
                && sz > 0
            {
                item.size = sz;
            }
        }
        "downloadvolumefactor" => {
            if let Ok(f) = val.parse::<f64>() {
                item.download_factor = f;
                if f == 0.0 {
                    item.freeleech = true;
                }
            }
        }
        "uploadvolumefactor" => {
            if let Ok(f) = val.parse::<f64>() {
                item.upload_factor = f;
            }
        }
        _ => {}
    }
}

async fn search_prowlarr(
    http: &reqwest::Client,
    idx: &IndexerConfig,
    query: &str,
) -> Result<Vec<SearchResult>> {
    let mut base = idx.url.trim_end_matches('/').to_string();
    if !base.ends_with("/api/v1/search") {
        base.push_str("/api/v1/search");
    }
    let mut req = http
        .get(&base)
        .query(&[("query", query), ("type", "search")]);
    if !idx.api_key.is_empty() {
        req = req.header("X-Api-Key", &idx.api_key);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| BitError::backend(format!("prowlarr {}: {e}", idx.name)))?;
    if !resp.status().is_success() {
        return Err(BitError::backend(format!(
            "prowlarr HTTP {}",
            resp.status().as_u16()
        )));
    }
    let arr: Vec<Value> = resp.json().await.unwrap_or_default();
    Ok(arr
        .into_iter()
        .map(|it| {
            let free = it
                .get("indexerFlags")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter().any(|s| {
                        s.as_str()
                            .unwrap_or_default()
                            .to_ascii_lowercase()
                            .contains("freeleech")
                    })
                })
                .unwrap_or(false);
            SearchResult {
                search_result_id: None,
                title: it
                    .get("title")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                indexer: it
                    .get("indexer")
                    .and_then(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&idx.name)
                    .into(),
                source_type: "prowlarr".into(),
                info_hash: it
                    .get("infoHash")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
                magnet_uri: it
                    .get("magnetUrl")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                download_url: it
                    .get("downloadUrl")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                details_url: it
                    .get("infoUrl")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                size: it.get("size").and_then(|n| n.as_u64()).unwrap_or(0),
                seeders: it.get("seeders").and_then(|n| n.as_u64()).unwrap_or(0),
                leechers: it.get("leechers").and_then(|n| n.as_u64()).unwrap_or(0),
                category: String::new(),
                published_at: it
                    .get("publishDate")
                    .and_then(|s| s.as_str())
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc)),
                freeleech: free,
                download_factor: if free { 0.0 } else { 1.0 },
                upload_factor: 1.0,
                private: idx.private,
                release: None,
                score: 0.0,
                score_reasons: Vec::new(),
            }
        })
        .collect())
}

async fn search_torrentcsv(
    http: &reqwest::Client,
    idx: &IndexerConfig,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>> {
    let base = if idx.url.is_empty() {
        "https://torrents-csv.com/service/search"
    } else {
        idx.url.as_str()
    };
    let resp = http
        .get(base)
        .query(&[("q", query), ("size", &limit.to_string())])
        .send()
        .await
        .map_err(|e| BitError::backend(format!("torrentcsv {}: {e}", idx.name)))?;
    let body: Value = resp
        .json()
        .await
        .map_err(|e| BitError::backend(e.to_string()))?;
    let list = body
        .get("torrents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(list
        .into_iter()
        .filter_map(|it| {
            let h = it.get("infohash")?.as_str()?.trim().to_ascii_lowercase();
            let name = it
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_string();
            Some(SearchResult {
                search_result_id: None,
                magnet_uri: format!("magnet:?xt=urn:btih:{h}&dn={}", urlencoding::encode(&name)),
                title: name,
                indexer: idx.name.clone(),
                source_type: "torrentcsv".into(),
                info_hash: h,
                download_url: String::new(),
                details_url: String::new(),
                size: it.get("size_bytes").and_then(|n| n.as_u64()).unwrap_or(0),
                seeders: it.get("seeders").and_then(|n| n.as_u64()).unwrap_or(0),
                leechers: it.get("leechers").and_then(|n| n.as_u64()).unwrap_or(0),
                category: String::new(),
                published_at: it
                    .get("created_unix")
                    .and_then(|n| n.as_i64())
                    .and_then(|ts| DateTime::from_timestamp(ts, 0)),
                freeleech: false,
                download_factor: 1.0,
                upload_factor: 1.0,
                private: false,
                release: None,
                score: 0.0,
                score_reasons: Vec::new(),
            })
        })
        .collect())
}

async fn search_bitmagnet(
    http: &reqwest::Client,
    idx: &IndexerConfig,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>> {
    let gql = json!({
        "query": "query Search($q: String!, $limit: Int!) { torrentContent { search(queryString: $q, limit: $limit) { items { infoHash title seeders leechers publishedAt torrent { name size magnetUri } } } } }",
        "variables": { "q": query, "limit": limit }
    });
    let resp = http
        .post(&idx.url)
        .json(&gql)
        .send()
        .await
        .map_err(|e| BitError::backend(format!("bitmagnet {}: {e}", idx.name)))?;
    let body: Value = resp
        .json()
        .await
        .map_err(|e| BitError::backend(e.to_string()))?;
    let items = body
        .pointer("/data/torrentContent/search/items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(items
        .into_iter()
        .map(|it| SearchResult {
            search_result_id: None,
            title: it
                .pointer("/torrent/name")
                .and_then(|s| s.as_str())
                .or_else(|| it.get("title").and_then(|s| s.as_str()))
                .unwrap_or_default()
                .into(),
            indexer: idx.name.clone(),
            source_type: "bitmagnet".into(),
            info_hash: it
                .get("infoHash")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase(),
            magnet_uri: it
                .pointer("/torrent/magnetUri")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .into(),
            download_url: String::new(),
            details_url: String::new(),
            size: it
                .pointer("/torrent/size")
                .and_then(|n| n.as_u64())
                .unwrap_or(0),
            seeders: it.get("seeders").and_then(|n| n.as_u64()).unwrap_or(0),
            leechers: it.get("leechers").and_then(|n| n.as_u64()).unwrap_or(0),
            category: String::new(),
            published_at: None,
            freeleech: false,
            download_factor: 1.0,
            upload_factor: 1.0,
            private: false,
            release: None,
            score: 0.0,
            score_reasons: Vec::new(),
        })
        .collect())
}

async fn search_nyaa_rss(
    http: &reqwest::Client,
    idx: &IndexerConfig,
    query: &str,
) -> Result<Vec<SearchResult>> {
    let base = if idx.url.is_empty() {
        "https://nyaa.si/"
    } else {
        idx.url.as_str()
    };
    let resp = http
        .get(base)
        .query(&[("page", "rss"), ("q", query)])
        .send()
        .await
        .map_err(|e| BitError::backend(format!("nyaa {}: {e}", idx.name)))?;
    let xml = resp.text().await.unwrap_or_default();
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut cur: Option<SearchResult> = None;
    let mut tag = String::new();
    let mut text_buf = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = local_name(e.name().as_ref());
                if local == "item" {
                    cur = Some(SearchResult {
                        search_result_id: None,
                        title: String::new(),
                        indexer: idx.name.clone(),
                        source_type: "nyaa".into(),
                        info_hash: String::new(),
                        magnet_uri: String::new(),
                        download_url: String::new(),
                        details_url: String::new(),
                        size: 0,
                        seeders: 0,
                        leechers: 0,
                        category: String::new(),
                        published_at: None,
                        freeleech: false,
                        download_factor: 1.0,
                        upload_factor: 1.0,
                        private: false,
                        release: None,
                        score: 0.0,
                        score_reasons: Vec::new(),
                    });
                } else {
                    tag = local;
                    text_buf.clear();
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
                    push_xml_ref(&mut text_buf, &e);
                }
            }
            Ok(Event::End(e)) => {
                if local_name(e.name().as_ref()) == "item" {
                    if let Some(mut it) = cur.take() {
                        if !it.info_hash.is_empty() && it.magnet_uri.is_empty() {
                            it.magnet_uri = format!(
                                "magnet:?xt=urn:btih:{}&dn={}",
                                it.info_hash,
                                urlencoding::encode(&it.title)
                            );
                        }
                        out.push(it);
                    }
                } else if let Some(it) = cur.as_mut() {
                    let t = text_buf.trim().to_string();
                    if !t.is_empty() {
                        match tag.as_str() {
                            "title" => it.title = t,
                            "link" => it.download_url = t,
                            "guid" => it.details_url = t,
                            "seeders" => it.seeders = t.parse().unwrap_or(0),
                            "leechers" => it.leechers = t.parse().unwrap_or(0),
                            "infoHash" => it.info_hash = t.to_ascii_lowercase(),
                            "size" => it.size = parse_human_size(&t),
                            "category" => it.category = t,
                            _ => {}
                        }
                    }
                }
                tag.clear();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn local_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    s.rsplit(':').next().unwrap_or(&s).to_string()
}

fn parse_human_size(s: &str) -> u64 {
    let mut parts = s.split_whitespace();
    let num: f64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0.0);
    let unit = parts.next().unwrap_or("").to_ascii_uppercase();
    let mult = match unit.as_str() {
        "KIB" | "KB" => 1024.0,
        "MIB" | "MB" => 1024.0 * 1024.0,
        "GIB" | "GB" => 1024.0 * 1024.0 * 1024.0,
        "TIB" | "TB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (num * mult) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use axum::{Json, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn deduplicates_ranks_and_isolates_secrets_via_cache() {
        let app = Router::new()
            .route(
                "/torznab",
                get(|| async {
                    r#"<?xml version="1.0"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>
<item>
  <title>Dune.2024.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.7.1.Atmos-FraMeSToR</title>
  <link>https://pt.example.org/dl?id=1&amp;passkey=0123456789abcdef0123456789abcdef</link>
  <size>68000000000</size>
  <torznab:attr name="seeders" value="92"/>
  <torznab:attr name="infohash" value="1111111111111111111111111111111111111111"/>
  <torznab:attr name="downloadvolumefactor" value="0"/>
</item>
</channel></rss>"#
                }),
            )
            .route(
                "/csv",
                get(|| async {
                    Json(json!({
                        "torrents": [
                            {"infohash": "1111111111111111111111111111111111111111", "name": "Dune.2024.2160p.REMUX-DUP", "size_bytes": 68000000000u64, "seeders": 3, "leechers": 1},
                            {"infohash": "2222222222222222222222222222222222222222", "name": "Dune.2024.720p.WEBRip-LOW", "size_bytes": 1200000000u64, "seeders": 8, "leechers": 2}
                        ]
                    }))
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let agg = SearchAggregator::new(
            vec![
                IndexerConfig {
                    name: "pt".into(),
                    kind: "torznab".into(),
                    url: format!("http://{addr}/torznab"),
                    api_key: "key".into(),
                    enabled: true,
                    private: true,
                },
                IndexerConfig {
                    name: "pub".into(),
                    kind: "torrentcsv".into(),
                    url: format!("http://{addr}/csv"),
                    api_key: String::new(),
                    enabled: true,
                    private: false,
                },
            ],
            vec![],
        );
        let cache = SearchCache::default();
        let resp = agg
            .search(
                &SearchOptions {
                    query: "Dune".into(),
                    prefer_resolution: Some("2160p".into()),
                    prefer_source: Some("REMUX".into()),
                    freeleech_bonus: true,
                    redact_secrets: true,
                    limit: 10,
                    ..Default::default()
                },
                Some(&cache),
            )
            .await
            .unwrap();

        assert_eq!(resp.total, 2);
        let top = &resp.results[0];
        assert!(top.freeleech && top.seeders == 92);
        assert!(!top.download_url.contains("0123456789abcdef"));
        let rid = top.search_result_id.as_deref().unwrap();
        assert!(
            cache
                .lookup(rid)
                .unwrap()
                .source_url
                .contains("0123456789abcdef")
        );
    }
}
