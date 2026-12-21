use bit_core::blocklist::IpBlocklist;
use bit_core::config::BandwidthSchedule;
use bit_core::redact::{redact_string, redact_url};
use bit_core::{AddOptions, BitError, ListFilter, PreferencesMap, Result, Torrent, TorrentState};
use chrono::{Datelike, Local, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;
use url::Url;

use crate::RouterManager;

#[derive(Debug, Default)]
pub struct BlocklistRuntime {
    pub list: IpBlocklist,
    pub updated_at: i64,
    pub source: String,
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlocklistStatus {
    pub enabled: bool,
    pub entries: usize,
    pub updated_at: i64,
    pub source: String,
    pub url: String,
    pub file_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchScanItem {
    pub folder: String,
    pub file: String,
    pub profile: String,
    pub hash: String,
    pub name: String,
    pub action: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WatchScanReport {
    pub scanned_folders: usize,
    pub added: Vec<WatchScanItem>,
    pub skipped: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleEvalReport {
    pub enabled: bool,
    pub active_window: bool,
    pub changed: bool,
    pub alt_speed_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatioGroupActionItem {
    pub group: String,
    pub profile: String,
    pub hash: String,
    pub name: String,
    pub ratio: f64,
    pub seeding_minutes: i64,
    pub action: String,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skipped_reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RatioGroupReport {
    pub dry_run: bool,
    pub evaluated_torrents: usize,
    pub actions: Vec<RatioGroupActionItem>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookExecutionResult {
    pub hook: String,
    pub event: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// Extracts the normalized lowercase tracker hostname (or "trackerless" when empty).
pub fn tracker_host(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "trackerless".to_string();
    }
    if let Ok(u) = Url::parse(trimmed)
        && let Some(h) = u.host_str()
    {
        return h.to_ascii_lowercase();
    }
    // Fallback for bare domain strings returned by some backends.
    trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_start_matches("udp://")
        .split(['/', ':', '?'])
        .next()
        .unwrap_or("trackerless")
        .to_ascii_lowercase()
}

pub fn matches_tracker_filter(t: &Torrent, want: &str) -> bool {
    let w = want.trim().to_ascii_lowercase();
    if w.is_empty() || w == "all" {
        return true;
    }
    let host = tracker_host(&t.tracker);
    if w == "trackerless" || w == "none" || w == "dht" {
        return host == "trackerless";
    }
    host == w || host.ends_with(&format!(".{w}")) || host.contains(&w)
}

/// Evaluates whether a time-of-day / day-of-week bandwidth schedule window is active.
/// Supports both daytime windows (e.g. 09:00-23:00) and overnight windows (e.g. 23:00-07:00).
pub fn is_schedule_active(
    sched: &BandwidthSchedule,
    weekday_sun0: u8,
    hour: u8,
    minute: u8,
) -> bool {
    if !sched.enabled {
        return false;
    }
    let now_min = u16::from(hour) * 60 + u16::from(minute);
    let start_min =
        u16::from(sched.start_hour.min(23)) * 60 + u16::from(sched.start_minute.min(59));
    let end_min = u16::from(sched.end_hour.min(23)) * 60 + u16::from(sched.end_minute.min(59));

    if start_min == end_min {
        return sched.days.is_empty() || sched.days.contains(&weekday_sun0);
    }

    if start_min < end_min {
        let day_ok = sched.days.is_empty() || sched.days.contains(&weekday_sun0);
        day_ok && now_min >= start_min && now_min < end_min
    } else {
        // Overnight window wrapping past midnight: before end_min belongs to yesterday's start day.
        if now_min >= start_min {
            sched.days.is_empty() || sched.days.contains(&weekday_sun0)
        } else if now_min < end_min {
            let prev_day = (weekday_sun0 + 6) % 7;
            sched.days.is_empty() || sched.days.contains(&prev_day)
        } else {
            false
        }
    }
}

/// Returns curated multi-client tuning preference patches inspired by qBittorrent/Deluge/rTorrent/Transmission best practices.
pub fn preset_preferences(preset: &str) -> Result<PreferencesMap> {
    let mut m = PreferencesMap::new();
    match preset.trim().to_ascii_lowercase().as_str() {
        "balanced" => {
            m.insert("max_connec".into(), json!(300));
            m.insert("max_connec_per_torrent".into(), json!(80));
            m.insert("max_uploads".into(), json!(20));
            m.insert("max_uploads_per_torrent".into(), json!(6));
            m.insert("max_active_downloads".into(), json!(5));
            m.insert("max_active_uploads".into(), json!(10));
            m.insert("max_active_torrents".into(), json!(15));
            m.insert("dl_limit".into(), json!(0));
            m.insert("up_limit".into(), json!(0));
            m.insert("dht".into(), json!(true));
            m.insert("pex".into(), json!(true));
            m.insert("lsd".into(), json!(true));
            m.insert("preallocate_all".into(), json!(false));
        }
        "seedbox_racing" | "racing" => {
            // PT seedbox racing: maximize connection slots, disable public peer discovery.
            m.insert("max_connec".into(), json!(1200));
            m.insert("max_connec_per_torrent".into(), json!(200));
            m.insert("max_uploads".into(), json!(60));
            m.insert("max_uploads_per_torrent".into(), json!(20));
            m.insert("max_active_downloads".into(), json!(20));
            m.insert("max_active_uploads".into(), json!(50));
            m.insert("max_active_torrents".into(), json!(80));
            m.insert("dl_limit".into(), json!(0));
            m.insert("up_limit".into(), json!(0));
            m.insert("dht".into(), json!(false));
            m.insert("pex".into(), json!(false));
            m.insert("lsd".into(), json!(false));
            m.insert("preallocate_all".into(), json!(false));
        }
        "nas_archival" | "nas" => {
            // Low-memory long-term NAS seeding: conservative sockets, preallocation enabled, gentle caps.
            m.insert("max_connec".into(), json!(150));
            m.insert("max_connec_per_torrent".into(), json!(40));
            m.insert("max_uploads".into(), json!(12));
            m.insert("max_uploads_per_torrent".into(), json!(4));
            m.insert("max_active_downloads".into(), json!(2));
            m.insert("max_active_uploads".into(), json!(25));
            m.insert("max_active_torrents".into(), json!(30));
            m.insert("dl_limit".into(), json!(10_485_760));
            m.insert("up_limit".into(), json!(5_242_880));
            m.insert("preallocate_all".into(), json!(true));
        }
        "public_streaming" | "streaming" => {
            // Public swarm + low-latency media streaming.
            m.insert("max_connec".into(), json!(400));
            m.insert("max_connec_per_torrent".into(), json!(100));
            m.insert("max_uploads".into(), json!(15));
            m.insert("max_uploads_per_torrent".into(), json!(5));
            m.insert("max_active_downloads".into(), json!(4));
            m.insert("max_active_uploads".into(), json!(6));
            m.insert("max_active_torrents".into(), json!(10));
            m.insert("dl_limit".into(), json!(0));
            m.insert("up_limit".into(), json!(0));
            m.insert("dht".into(), json!(true));
            m.insert("pex".into(), json!(true));
            m.insert("lsd".into(), json!(true));
        }
        other => {
            return Err(BitError::invalid_input(format!(
                "unknown preset \"{other}\" (expected balanced, seedbox_racing, nas_archival, or public_streaming)"
            )));
        }
    }
    Ok(m)
}

impl RouterManager {
    pub fn blocklist_status(&self) -> BlocklistStatus {
        let cfg = self.config().blocklist;
        let rt = self.blocklist.read().unwrap();
        BlocklistStatus {
            enabled: cfg.enabled,
            entries: rt.list.len(),
            updated_at: rt.updated_at,
            source: rt.source.clone(),
            url: redact_url(&cfg.url),
            file_path: cfg.file_path,
            last_error: rt.last_error.clone(),
        }
    }

    pub fn check_blocklist_ip(&self, ip: &str) -> bool {
        let cfg = self.config().blocklist;
        if !cfg.enabled {
            return false;
        }
        self.blocklist.read().unwrap().list.contains_str(ip)
    }

    pub async fn reload_blocklist(&self) -> Result<BlocklistStatus> {
        let cfg = self.config().blocklist;
        let mut combined = String::new();
        let mut source = String::new();

        if !cfg.file_path.trim().is_empty() {
            let p = Path::new(&cfg.file_path);
            if p.exists() {
                let text = std::fs::read_to_string(p)?;
                combined.push_str(&text);
                combined.push('\n');
                source = cfg.file_path.clone();
            } else if cfg.url.trim().is_empty() {
                let msg = format!("blocklist file not found: {}", cfg.file_path);
                self.blocklist.write().unwrap().last_error = msg.clone();
                return Err(BitError::not_found("blocklist", &cfg.file_path));
            }
        }

        if !cfg.url.trim().is_empty() {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| BitError::backend(format!("blocklist http client: {e}")))?;
            match client.get(&cfg.url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp
                        .text()
                        .await
                        .map_err(|e| BitError::backend(format!("read blocklist response: {e}")))?;
                    combined.push_str(&body);
                    combined.push('\n');
                    source = redact_url(&cfg.url);
                }
                Ok(resp) => {
                    let msg = format!("blocklist URL returned HTTP {}", resp.status());
                    self.blocklist.write().unwrap().last_error = msg.clone();
                    return Err(BitError::backend(msg));
                }
                Err(e) => {
                    let msg = redact_string(&format!("fetch blocklist failed: {e}"));
                    self.blocklist.write().unwrap().last_error = msg.clone();
                    return Err(BitError::backend(msg));
                }
            }
        }

        let parsed = IpBlocklist::parse(&combined);
        let now = chrono::Utc::now().timestamp();
        {
            let mut rt = self.blocklist.write().unwrap();
            rt.list = parsed;
            rt.updated_at = now;
            rt.source = source;
            rt.last_error.clear();
        }
        Ok(self.blocklist_status())
    }

    /// Scans peers on connected backends and bans any IP matching the active blocklist.
    pub async fn enforce_blocklist_on_peers(&self) -> usize {
        let cfg = self.config().blocklist;
        if !cfg.enabled || self.blocklist.read().unwrap().list.is_empty() {
            return 0;
        }
        let mut total_banned = 0usize;
        for prof in self.profile_names() {
            let Ok(b) = self.backend(Some(&prof)) else {
                continue;
            };
            let caps = b.capabilities();
            if !caps.peers_inspect || !caps.ban_peers {
                continue;
            }
            let Ok(torrents) = b.list_torrents(&ListFilter::default()).await else {
                continue;
            };
            let mut to_ban: HashSet<String> = HashSet::new();
            for t in torrents {
                if t.download_speed == 0 && t.upload_speed == 0 {
                    continue;
                }
                if let Ok(peers) = b.get_peers(&t.hash).await {
                    let rt = self.blocklist.read().unwrap();
                    for p in peers {
                        if rt.list.contains_str(&p.address) {
                            to_ban.insert(format!("{}:{}", p.address, p.port));
                        }
                    }
                }
            }
            if !to_ban.is_empty() {
                let list: Vec<String> = to_ban.into_iter().collect();
                if b.ban_peers(&list).await.is_ok() {
                    total_banned += list.len();
                }
            }
        }
        total_banned
    }

    /// Scans all enabled watch folders for `.torrent` files and ingests them via smart PT/BD routing.
    pub async fn scan_watch_folders(&self, retry_failed: bool) -> WatchScanReport {
        let cfg = self.config();
        let mut report = WatchScanReport::default();

        for wf in cfg.watch_folders.into_iter().filter(|w| w.enabled) {
            report.scanned_folders += 1;
            let dir = Path::new(&wf.dir);
            if !dir.is_dir() {
                report
                    .errors
                    .push(format!("[{}] watch dir missing: {}", wf.name, wf.dir));
                continue;
            }
            let Ok(entries) = std::fs::read_dir(dir) else {
                report
                    .errors
                    .push(format!("[{}] cannot read dir: {}", wf.name, wf.dir));
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(fname) = path.file_name().and_then(|s| s.to_str()).map(String::from)
                else {
                    continue;
                };
                if fname.starts_with('.') || !fname.to_ascii_lowercase().ends_with(".torrent") {
                    continue;
                }
                let mtime = entry.metadata().and_then(|m| m.modified()).ok();
                if !retry_failed
                    && let Some(mt) = mtime
                    && self.failed_watch_files.read().unwrap().get(&path) == Some(&mt)
                {
                    report.skipped += 1;
                    continue;
                }
                let bytes = match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => {
                        report
                            .errors
                            .push(format!("[{}] read {}: {e}", wf.name, fname));
                        continue;
                    }
                };
                let target_prof = if wf.target_profile.trim().is_empty() {
                    None
                } else {
                    Some(wf.target_profile.as_str())
                };
                let save_path = if wf.save_path.trim().is_empty() {
                    None
                } else {
                    Some(wf.save_path.clone())
                };
                let category = if wf.category.trim().is_empty() {
                    None
                } else {
                    Some(wf.category.clone())
                };
                match self
                    .add_torrent_smart(
                        target_prof,
                        AddOptions {
                            torrent_bytes: Some(bytes),
                            filename: Some(fname.to_string()),
                            save_path,
                            category,
                            tags: wf.tags.clone(),
                            paused: wf.paused,
                            ..Default::default()
                        },
                    )
                    .await
                {
                    Ok(res) => {
                        self.failed_watch_files.write().unwrap().remove(&path);
                        let action = if wf.delete_after_add {
                            let _ = std::fs::remove_file(&path);
                            "deleted".to_string()
                        } else {
                            let added_dir = dir.join(".added");
                            let _ = std::fs::create_dir_all(&added_dir);
                            let dest = added_dir.join(&fname);
                            if std::fs::rename(&path, &dest).is_err() {
                                let _ = std::fs::remove_file(&path);
                            }
                            "archived".to_string()
                        };
                        report.added.push(WatchScanItem {
                            folder: wf.name.clone(),
                            file: fname,
                            profile: res.profile,
                            hash: res.hash,
                            name: res.name,
                            action,
                        });
                    }
                    Err(e) => {
                        if let Some(mt) = mtime {
                            self.failed_watch_files.write().unwrap().insert(path, mt);
                        }
                        report.errors.push(format!(
                            "[{}] {}: {}",
                            wf.name,
                            fname,
                            redact_string(&e.message)
                        ));
                    }
                }
            }
        }
        report
    }

    /// Evaluates the configured Bandwidth Schedule and syncs Alt-Speed (Turtle Mode) on the default backend.
    pub async fn evaluate_bandwidth_schedule(&self) -> Result<ScheduleEvalReport> {
        let sched = self.config().bandwidth_schedule;
        if !sched.enabled {
            return Ok(ScheduleEvalReport {
                enabled: false,
                active_window: false,
                changed: false,
                alt_speed_enabled: false,
            });
        }
        let now = Local::now();
        let weekday_sun0 = now.weekday().num_days_from_sunday() as u8;
        let want_alt =
            is_schedule_active(&sched, weekday_sun0, now.hour() as u8, now.minute() as u8);

        let b = self.backend(None)?;
        if sched.alt_download_limit > 0 || sched.alt_upload_limit > 0 {
            let mut patch = PreferencesMap::new();
            if sched.alt_download_limit > 0 {
                patch.insert("alt_dl_limit".into(), json!(sched.alt_download_limit));
            }
            if sched.alt_upload_limit > 0 {
                patch.insert("alt_up_limit".into(), json!(sched.alt_upload_limit));
            }
            let _ = b.set_preferences(patch).await;
        }
        let stats = b.get_transfer_stats().await?;
        let mut changed = false;
        let mut cur = stats.alt_speed_enabled;
        if cur != want_alt {
            cur = b.toggle_alt_speed().await?;
            changed = true;
        }
        Ok(ScheduleEvalReport {
            enabled: true,
            active_window: want_alt,
            changed,
            alt_speed_enabled: cur,
        })
    }

    /// Evaluates ruTorrent/Deluge-style Ratio Groups across all profiles with protected-tag safety.
    pub async fn evaluate_ratio_groups(&self, dry_run: bool) -> Result<RatioGroupReport> {
        let cfg = self.config();
        let mut report = RatioGroupReport {
            dry_run,
            ..Default::default()
        };
        let enabled_groups: Vec<_> = cfg.ratio_groups.into_iter().filter(|g| g.enabled).collect();
        if enabled_groups.is_empty() {
            return Ok(report);
        }
        let (torrents, errs) = self
            .list_torrents(Some("all"), &ListFilter::default())
            .await?;
        for (p, e) in errs {
            report.errors.push(format!("[{p}] {e}"));
        }
        report.evaluated_torrents = torrents.len();

        for t in &torrents {
            if t.progress < 1.0 {
                continue;
            }
            let is_protected = t.tags.iter().any(|tag| {
                cfg.safety
                    .protected_tags
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(tag))
            });
            let host = tracker_host(&t.tracker);
            let seed_mins = t.seeding_time / 60;

            for g in &enabled_groups {
                if !g.categories.is_empty()
                    && !g
                        .categories
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case(&t.category))
                {
                    continue;
                }
                if !g.tags.is_empty()
                    && !g
                        .tags
                        .iter()
                        .any(|gt| t.tags.iter().any(|tt| tt.eq_ignore_ascii_case(gt)))
                {
                    continue;
                }
                if !g.tracker_domains.is_empty()
                    && !g.tracker_domains.iter().any(|d| {
                        let dl = d.trim().to_ascii_lowercase();
                        host == dl || host.ends_with(&format!(".{dl}"))
                    })
                {
                    continue;
                }
                // Respect minimum floor constraints (never stop before H&R floor is satisfied).
                if g.min_ratio > 0.0 && t.ratio < g.min_ratio {
                    continue;
                }
                if g.min_seeding_minutes > 0 && seed_mins < g.min_seeding_minutes {
                    continue;
                }
                let ratio_hit = g.max_ratio > 0.0 && t.ratio >= g.max_ratio;
                let time_hit = g.max_seeding_minutes > 0 && seed_mins >= g.max_seeding_minutes;
                if !ratio_hit && !time_hit {
                    continue;
                }

                let act = g.action.trim().to_ascii_lowercase();
                if (act == "pause" || act == "stop")
                    && matches!(t.state, TorrentState::Stopped | TorrentState::Paused)
                {
                    continue;
                }
                if let Some(tag_name) = g.action.trim().strip_prefix("tag:")
                    && t.tags
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(tag_name.trim()))
                {
                    continue;
                }

                let mut item = RatioGroupActionItem {
                    group: g.name.clone(),
                    profile: t.profile.clone(),
                    hash: t.hash.clone(),
                    name: t.name.clone(),
                    ratio: t.ratio,
                    seeding_minutes: seed_mins,
                    action: g.action.clone(),
                    applied: false,
                    skipped_reason: String::new(),
                };

                if act == "remove" && is_protected {
                    item.skipped_reason = "blocked by protected_tags safety rule".into();
                    report.actions.push(item);
                    break;
                }

                if !dry_run {
                    match self.backend(Some(&t.profile)) {
                        Ok(b) => {
                            let res = if act == "pause" || act == "stop" {
                                b.stop_torrents(std::slice::from_ref(&t.hash)).await
                            } else if act == "remove" {
                                // Never auto-delete local files from ratio groups.
                                b.remove_torrents(std::slice::from_ref(&t.hash), false)
                                    .await
                            } else if let Some(tag_name) = g.action.trim().strip_prefix("tag:") {
                                b.add_tags(
                                    std::slice::from_ref(&t.hash),
                                    &[tag_name.trim().to_string()],
                                )
                                .await
                            } else {
                                Err(BitError::invalid_input(format!(
                                    "unsupported ratio group action: {}",
                                    g.action
                                )))
                            };
                            match res {
                                Ok(()) => item.applied = true,
                                Err(e) => {
                                    report.errors.push(format!(
                                        "[{}] {} {}: {}",
                                        g.name,
                                        t.hash,
                                        g.action,
                                        redact_string(&e.message)
                                    ));
                                }
                            }
                        }
                        Err(e) => {
                            report.errors.push(format!("[{}] {}", t.profile, e.message));
                        }
                    }
                }
                report.actions.push(item);
                break; // At most one ratio group fires per torrent per sweep.
            }
        }
        Ok(report)
    }

    /// Dispatches matching configured webhook URLs and external commands for an event (`on_added`, `on_completed`, `on_error`).
    pub async fn fire_hooks(&self, event: &str, payload: Value) -> Vec<HookExecutionResult> {
        let hooks: Vec<_> = self
            .config()
            .hooks
            .into_iter()
            .filter(|h| h.enabled && h.event.eq_ignore_ascii_case(event))
            .collect();
        if hooks.is_empty() {
            return Vec::new();
        }
        let safe_json =
            redact_string(&serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into()));
        let safe_payload: Value = serde_json::from_str(&safe_json).unwrap_or_else(|_| json!({}));
        let body = json!({
            "event": event,
            "timestamp": chrono::Utc::now().timestamp(),
            "torrent": safe_payload,
        });
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .ok();

        let mut results = Vec::new();
        for h in hooks {
            if !h.webhook_url.trim().is_empty() {
                let res = if let Some(c) = &client {
                    match c.post(&h.webhook_url).json(&body).send().await {
                        Ok(r) if r.status().is_success() => HookExecutionResult {
                            hook: h.name.clone(),
                            event: event.to_string(),
                            ok: true,
                            detail: format!("webhook HTTP {}", r.status()),
                        },
                        Ok(r) => HookExecutionResult {
                            hook: h.name.clone(),
                            event: event.to_string(),
                            ok: false,
                            detail: format!("webhook HTTP {}", r.status()),
                        },
                        Err(e) => HookExecutionResult {
                            hook: h.name.clone(),
                            event: event.to_string(),
                            ok: false,
                            detail: redact_string(&format!("webhook error: {e}")),
                        },
                    }
                } else {
                    HookExecutionResult {
                        hook: h.name.clone(),
                        event: event.to_string(),
                        ok: false,
                        detail: "http client init failed".into(),
                    }
                };
                results.push(res);
            }
            if !h.command.trim().is_empty() {
                let hash = body["torrent"]["hash"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let name = body["torrent"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let save_path = body["torrent"]["save_path"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let category = body["torrent"]["category"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let profile = body["torrent"]["profile"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();

                let mut cmd = tokio::process::Command::new("sh");
                cmd.arg("-c")
                    .arg(&h.command)
                    .env("BIT_EVENT", event)
                    .env("BIT_TORRENT_HASH", &hash)
                    .env("BIT_TORRENT_NAME", &name)
                    .env("BIT_SAVE_PATH", &save_path)
                    .env("BIT_CATEGORY", &category)
                    .env("BIT_PROFILE", &profile)
                    .env("BIT_PAYLOAD_JSON", &safe_json);

                let res = match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
                    Ok(Ok(out)) => HookExecutionResult {
                        hook: h.name.clone(),
                        event: event.to_string(),
                        ok: out.status.success(),
                        detail: format!("cmd exit={}", out.status.code().unwrap_or(-1)),
                    },
                    Ok(Err(e)) => HookExecutionResult {
                        hook: h.name.clone(),
                        event: event.to_string(),
                        ok: false,
                        detail: format!("cmd spawn failed: {e}"),
                    },
                    Err(_) => HookExecutionResult {
                        hook: h.name.clone(),
                        event: event.to_string(),
                        ok: false,
                        detail: "cmd timed out after 30s".into(),
                    },
                };
                results.push(res);
            }
        }
        results
    }

    /// Detects newly completed or errored torrents and fires `on_completed` / `on_error` hooks.
    pub async fn poll_lifecycle_hooks(&self) -> usize {
        let has_lifecycle_hooks = self.config().hooks.iter().any(|h| {
            h.enabled
                && (h.event.eq_ignore_ascii_case("on_completed")
                    || h.event.eq_ignore_ascii_case("on_error"))
        });
        if !has_lifecycle_hooks {
            return 0;
        }
        let Ok((torrents, _)) = self
            .list_torrents(Some("all"), &ListFilter::default())
            .await
        else {
            return 0;
        };
        let first_run = !self
            .hooks_initialized
            .swap(true, std::sync::atomic::Ordering::SeqCst);

        let mut newly_completed = Vec::new();
        let mut newly_errored = Vec::new();
        {
            let mut done_set = self.known_completed.write().unwrap();
            let mut err_set = self.known_errored.write().unwrap();
            for t in &torrents {
                let key = format!("{}:{}", t.profile, t.hash);
                if t.progress >= 1.0 && done_set.insert(key.clone()) && !first_run {
                    newly_completed.push(t.clone());
                }
                if t.state == TorrentState::Error && err_set.insert(key) && !first_run {
                    newly_errored.push(t.clone());
                }
            }
        }

        let mut fired = 0usize;
        for t in newly_completed {
            let res = self
                .fire_hooks("on_completed", serde_json::to_value(&t).unwrap_or_default())
                .await;
            fired += res.len();
        }
        for t in newly_errored {
            let res = self
                .fire_hooks("on_error", serde_json::to_value(&t).unwrap_or_default())
                .await;
            fired += res.len();
        }
        fired
    }

    pub async fn apply_preset(
        &self,
        profile: Option<&str>,
        preset: &str,
    ) -> Result<PreferencesMap> {
        let patch = preset_preferences(preset)?;
        let b = self.backend(profile)?;
        b.set_preferences(patch.clone()).await?;
        Ok(patch)
    }
}
