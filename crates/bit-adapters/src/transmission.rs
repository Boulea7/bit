use async_trait::async_trait;
use base64::Engine as _;
use bit_core::redact::{redact_string, redact_torrent, redact_url};
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, Capabilities, FilePriority, FlagOptions,
    GlobalLimitOptions, LimitOptions, ListFilter, Peer, PreferencesMap, QueueAction, Result,
    Torrent, TorrentFile, TorrentState, Tracker, TransferStats,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct TransmissionOptions {
    pub profile: String,
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

pub struct TransmissionClient {
    opts: TransmissionOptions,
    rpc_url: String,
    http: reqwest::Client,
    session_id: Arc<Mutex<String>>,
}

impl TransmissionClient {
    pub fn new(opts: TransmissionOptions) -> Result<Self> {
        if opts.base_url.trim().is_empty() {
            return Err(BitError::invalid_input("transmission url is required"));
        }
        let mut rpc_url = opts.base_url.trim_end_matches('/').to_string();
        if !rpc_url.ends_with("/transmission/rpc") {
            rpc_url.push_str("/transmission/rpc");
        }
        let timeout = if opts.timeout_sec == 0 {
            20
        } else {
            opts.timeout_sec
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout))
            .danger_accept_invalid_certs(opts.insecure_tls)
            .user_agent("bit/0.2")
            .build()
            .map_err(|e| BitError::backend(e.to_string()))?;
        Ok(Self {
            opts,
            rpc_url,
            http,
            session_id: Arc::new(Mutex::new(String::new())),
        })
    }

    async fn call(&self, method: &str, arguments: Value) -> Result<Value> {
        let body = json!({ "method": method, "arguments": arguments });
        for _ in 0..2 {
            let sid = self.session_id.lock().await.clone();
            let mut req = self.http.post(&self.rpc_url).json(&body);
            if !self.opts.username.is_empty() {
                req = req.basic_auth(&self.opts.username, Some(&self.opts.password));
            }
            if !sid.is_empty() {
                req = req.header("X-Transmission-Session-Id", sid);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| BitError::backend(format!("transmission RPC {method}: {e}")))?;
            if resp.status() == reqwest::StatusCode::CONFLICT
                && let Some(h) = resp.headers().get("X-Transmission-Session-Id")
                && let Ok(s) = h.to_str()
            {
                *self.session_id.lock().await = s.to_string();
                continue;
            }
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED
                || resp.status() == reqwest::StatusCode::FORBIDDEN
            {
                return Err(BitError::auth_failed("transmission authentication failed"));
            }
            let status = resp.status();
            let raw = resp
                .bytes()
                .await
                .map_err(|e| BitError::backend(e.to_string()))?;
            if !status.is_success() {
                return Err(BitError::backend(format!(
                    "transmission HTTP {}",
                    status.as_u16()
                )));
            }
            let parsed: Value = serde_json::from_slice(&raw)?;
            if parsed.get("result").and_then(|v| v.as_str()) != Some("success") {
                return Err(BitError::backend(format!(
                    "transmission RPC error: {}",
                    parsed
                        .get("result")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown")
                )));
            }
            return Ok(parsed.get("arguments").cloned().unwrap_or(Value::Null));
        }
        Err(BitError::backend(
            "transmission session-id handshake failed",
        ))
    }
}

const TR_FIELDS: &[&str] = &[
    "id",
    "hashString",
    "name",
    "status",
    "percentDone",
    "totalSize",
    "downloadedEver",
    "uploadedEver",
    "rateDownload",
    "rateUpload",
    "uploadRatio",
    "eta",
    "peersSendingToUs",
    "peersGettingFromUs",
    "queuePosition",
    "labels",
    "downloadDir",
    "isPrivate",
    "comment",
    "addedDate",
    "doneDate",
    "secondsSeeding",
    "downloadLimit",
    "downloadLimited",
    "uploadLimit",
    "uploadLimited",
    "seedRatioLimit",
    "seedIdleLimit",
    "errorString",
    "trackers",
    "magnetLink",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrTorrent {
    hash_string: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: i32,
    #[serde(default)]
    percent_done: f64,
    #[serde(default)]
    total_size: u64,
    #[serde(default)]
    downloaded_ever: u64,
    #[serde(default)]
    uploaded_ever: u64,
    #[serde(default)]
    rate_download: u64,
    #[serde(default)]
    rate_upload: u64,
    #[serde(default)]
    upload_ratio: f64,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    peers_sending_to_us: i64,
    #[serde(default)]
    peers_getting_from_us: i64,
    #[serde(default)]
    queue_position: i64,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    download_dir: String,
    #[serde(default)]
    is_private: bool,
    #[serde(default)]
    comment: String,
    #[serde(default)]
    added_date: i64,
    #[serde(default)]
    done_date: i64,
    #[serde(default)]
    seconds_seeding: i64,
    #[serde(default)]
    download_limit: i64,
    #[serde(default)]
    download_limited: bool,
    #[serde(default)]
    upload_limit: i64,
    #[serde(default)]
    upload_limited: bool,
    #[serde(default)]
    seed_ratio_limit: f64,
    #[serde(default)]
    seed_idle_limit: i64,
    #[serde(default)]
    error_string: String,
    #[serde(default)]
    magnet_link: String,
    #[serde(default)]
    trackers: Vec<TrTrackerSimple>,
}

#[derive(Deserialize)]
struct TrTrackerSimple {
    announce: String,
}

#[async_trait]
impl Backend for TransmissionClient {
    fn name(&self) -> &str {
        &self.opts.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Transmission
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: true,
            file_priority: true,
            tags: true,
            queue_priority: true,
            per_torrent_limits: true,
            share_limits: true,
            global_limits: true,
            alt_speed: true,
            tracker_management: true,
            peers_inspect: true,
            move_location: true,
            rename: true,
            rename_file_folder: true,
            recheck: true,
            reannounce: true,
            preferences: true,
            ..Default::default()
        }
    }

    async fn list_torrents(&self, f: &ListFilter) -> Result<Vec<Torrent>> {
        let mut args = json!({ "fields": TR_FIELDS });
        if !f.hashes.is_empty() {
            args["ids"] = json!(f.hashes);
        }
        let resp = self.call("torrent-get", args).await?;
        let raw_list: Vec<TrTorrent> =
            serde_json::from_value(resp.get("torrents").cloned().unwrap_or(json!([])))?;
        let mut out: Vec<Torrent> = raw_list
            .into_iter()
            .map(|it| convert_tr(&self.opts.profile, it))
            .filter(|t| {
                if let Some(q) = &f.query
                    && !q.is_empty()
                    && !t
                        .name
                        .to_ascii_lowercase()
                        .contains(&q.to_ascii_lowercase())
                {
                    return false;
                }
                if let Some(tag) = &f.tag
                    && !tag.is_empty()
                    && !t.tags.iter().any(|x| x.eq_ignore_ascii_case(tag))
                {
                    return false;
                }
                if let Some(cat) = &f.category
                    && !cat.is_empty()
                    && !t.tags.iter().any(|x| x.eq_ignore_ascii_case(cat))
                {
                    return false;
                }
                if let Some(st) = &f.state
                    && !st.is_empty()
                    && !st.eq_ignore_ascii_case("all")
                    && t.state.to_string() != st.to_ascii_lowercase()
                {
                    return false;
                }
                true
            })
            .collect();
        if let Some(lim) = f.limit
            && lim > 0
            && out.len() > lim
        {
            out.truncate(lim);
        }
        Ok(out)
    }

    async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
        self.list_torrents(&ListFilter {
            hashes: vec![hash.to_string()],
            ..Default::default()
        })
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| BitError::not_found("torrent", hash))
    }

    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        let mut args = json!({ "paused": opts.paused });
        let mut raw_bytes = opts.torrent_bytes.clone();
        if raw_bytes.is_none()
            && let Some(src) = &opts.source
        {
            let low = src.trim().to_ascii_lowercase();
            if !low.starts_with("magnet:?")
                && !low.starts_with("http://")
                && !low.starts_with("https://")
                && Path::new(src.trim()).exists()
            {
                raw_bytes = Some(std::fs::read(src.trim())?);
            }
        }
        if let Some(b) = raw_bytes {
            args["metainfo"] = json!(base64::engine::general_purpose::STANDARD.encode(b));
        } else if let Some(src) = &opts.source {
            args["filename"] = json!(src);
        } else {
            return Err(BitError::invalid_input("source or torrent_bytes required"));
        }
        if let Some(sp) = opts.save_path
            && !sp.is_empty()
        {
            args["download-dir"] = json!(sp);
        }
        let mut labels = opts.tags;
        if let Some(cat) = opts.category
            && !cat.is_empty()
        {
            labels.push(cat);
        }
        if !labels.is_empty() {
            args["labels"] = json!(labels);
        }
        let resp = self.call("torrent-add", args).await?;
        let added = resp
            .get("torrent-added")
            .or_else(|| resp.get("torrent-duplicate"));
        Ok(AddResult {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Transmission,
            hash: added
                .and_then(|v| v.get("hashString"))
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase(),
            name: added
                .and_then(|v| v.get("name"))
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_string(),
            private: false,
            routed_by: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("torrent-start", ids_arg(hashes)).await?;
        Ok(())
    }

    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("torrent-stop", ids_arg(hashes)).await?;
        Ok(())
    }

    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        let mut args = ids_arg(hashes);
        args["delete-local-data"] = json!(delete_files);
        self.call("torrent-remove", args).await?;
        Ok(())
    }

    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("torrent-verify", ids_arg(hashes)).await?;
        Ok(())
    }

    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("torrent-reannounce", ids_arg(hashes)).await?;
        Ok(())
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        let resp = self
            .call(
                "torrent-get",
                json!({ "ids": [hash], "fields": ["files", "fileStats"] }),
            )
            .await?;
        let t = resp
            .get("torrents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .ok_or_else(|| BitError::not_found("torrent", hash))?;
        let files = t
            .get("files")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let stats = t
            .get("fileStats")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(files
            .into_iter()
            .enumerate()
            .map(|(i, f)| {
                let len = f.get("length").and_then(|v| v.as_u64()).unwrap_or(0);
                let done = f
                    .get("bytesCompleted")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let st = stats.get(i);
                let wanted = st
                    .and_then(|s| s.get("wanted"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let prio_num = st
                    .and_then(|s| s.get("priority"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let prio = if !wanted {
                    FilePriority::Skip
                } else if prio_num > 0 {
                    FilePriority::High
                } else {
                    FilePriority::Normal
                };
                TorrentFile {
                    index: i,
                    path: f
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    size: len,
                    progress: if len > 0 {
                        done as f64 / len as f64
                    } else {
                        1.0
                    },
                    priority: prio,
                    availability: 1.0,
                    is_seed: done >= len,
                }
            })
            .collect())
    }

    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        let mut args = json!({ "ids": [hash] });
        match priority {
            FilePriority::Skip => args["files-unwanted"] = json!(file_indices),
            FilePriority::High | FilePriority::Max => {
                args["files-wanted"] = json!(file_indices);
                args["priority-high"] = json!(file_indices);
            }
            FilePriority::Normal => {
                args["files-wanted"] = json!(file_indices);
                args["priority-normal"] = json!(file_indices);
            }
        }
        self.call("torrent-set", args).await?;
        Ok(())
    }

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        let resp = self
            .call(
                "torrent-get",
                json!({ "ids": [hash], "fields": ["trackerStats"] }),
            )
            .await?;
        let t = resp
            .get("torrents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .ok_or_else(|| BitError::not_found("torrent", hash))?;
        let stats = t
            .get("trackerStats")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(stats
            .into_iter()
            .map(|ts| {
                let ok = ts
                    .get("lastAnnounceSucceeded")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let msg = ts
                    .get("lastAnnounceResult")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                Tracker {
                    url: redact_url(
                        ts.get("announce")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default(),
                    ),
                    status: if ok || msg.is_empty() {
                        "working"
                    } else {
                        "error"
                    }
                    .to_string(),
                    tier: ts.get("tier").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    num_peers: 0,
                    num_seeds: ts.get("seederCount").and_then(|v| v.as_i64()).unwrap_or(0),
                    num_leeches: ts.get("leecherCount").and_then(|v| v.as_i64()).unwrap_or(0),
                    num_downloaded: ts
                        .get("downloadCount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    message: redact_string(msg),
                }
            })
            .collect())
    }

    async fn add_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.call("torrent-set", json!({ "ids": [hash], "trackerAdd": urls }))
            .await?;
        Ok(())
    }

    async fn edit_tracker(&self, hash: &str, orig_url: &str, new_url: &str) -> Result<()> {
        let resp = self
            .call(
                "torrent-get",
                json!({ "ids": [hash], "fields": ["trackers"] }),
            )
            .await?;
        let id = resp
            .pointer("/torrents/0/trackers")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter().find(|t| {
                    let ann = t.get("announce").and_then(|s| s.as_str()).unwrap_or("");
                    ann == orig_url || redact_url(ann) == orig_url
                })
            })
            .and_then(|t| t.get("id").and_then(|i| i.as_i64()))
            .ok_or_else(|| BitError::not_found("tracker", orig_url))?;
        self.call(
            "torrent-set",
            json!({ "ids": [hash], "trackerReplace": [id, new_url] }),
        )
        .await?;
        Ok(())
    }

    async fn remove_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        let resp = self
            .call(
                "torrent-get",
                json!({ "ids": [hash], "fields": ["trackers"] }),
            )
            .await?;
        let ids: Vec<i64> = resp
            .pointer("/torrents/0/trackers")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|t| {
                        let ann = t.get("announce").and_then(|s| s.as_str()).unwrap_or("");
                        urls.iter().any(|u| u == ann || u == &redact_url(ann))
                    })
                    .filter_map(|t| t.get("id").and_then(|i| i.as_i64()))
                    .collect()
            })
            .unwrap_or_default();
        if !ids.is_empty() {
            self.call(
                "torrent-set",
                json!({ "ids": [hash], "trackerRemove": ids }),
            )
            .await?;
        }
        Ok(())
    }

    async fn get_piece_states(&self, hash: &str) -> Result<Vec<u8>> {
        let resp = self
            .call(
                "torrent-get",
                json!({ "ids": [hash], "fields": ["pieces", "pieceCount"] }),
            )
            .await?;
        let t = resp
            .pointer("/torrents/0")
            .ok_or_else(|| BitError::not_found("torrent", hash))?;
        let count = t.get("pieceCount").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let b64 = t.get("pieces").and_then(|v| v.as_str()).unwrap_or("");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap_or_default();
        let mut states = Vec::with_capacity(count);
        for i in 0..count {
            let byte = bytes.get(i / 8).copied().unwrap_or(0);
            let have = (byte & (0x80 >> (i % 8))) != 0;
            states.push(if have { 2 } else { 0 });
        }
        Ok(states)
    }

    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        let resp = self
            .call("torrent-get", json!({ "ids": [hash], "fields": ["peers"] }))
            .await?;
        let t = resp
            .get("torrents")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .ok_or_else(|| BitError::not_found("torrent", hash))?;
        let peers = t
            .get("peers")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(peers
            .into_iter()
            .map(|p| Peer {
                address: p
                    .get("address")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
                port: p.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                client: p
                    .get("clientName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
                country: String::new(),
                progress: p.get("progress").and_then(|v| v.as_f64()).unwrap_or(0.0),
                download_speed: p.get("rateToClient").and_then(|v| v.as_u64()).unwrap_or(0),
                upload_speed: p.get("rateToPeer").and_then(|v| v.as_u64()).unwrap_or(0),
                downloaded: 0,
                uploaded: 0,
                flags: p
                    .get("flagStr")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
                connection: String::new(),
                relevance: 0.0,
            })
            .collect())
    }

    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        let mut args = ids_arg(hashes);
        args["location"] = json!(location);
        args["move"] = json!(true);
        self.call("torrent-set-location", args).await?;
        Ok(())
    }

    async fn rename_torrent(&self, hash: &str, name: &str) -> Result<()> {
        let t = self.get_torrent(hash).await?;
        self.call(
            "torrent-rename-path",
            json!({ "ids": [hash], "path": t.name, "name": name }),
        )
        .await?;
        Ok(())
    }

    async fn rename_file(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.call(
            "torrent-rename-path",
            json!({ "ids": [hash], "path": old_path, "name": new_path }),
        )
        .await?;
        Ok(())
    }

    async fn rename_folder(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.rename_file(hash, old_path, new_path).await
    }

    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        let m = match action {
            QueueAction::Top => "queue-move-top",
            QueueAction::Up => "queue-move-up",
            QueueAction::Down => "queue-move-down",
            QueueAction::Bottom => "queue-move-bottom",
        };
        self.call(m, ids_arg(hashes)).await?;
        Ok(())
    }

    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        let mut args = ids_arg(hashes);
        if let Some(dl) = limits.download_limit {
            args["downloadLimited"] = json!(dl > 0);
            if dl > 0 {
                args["downloadLimit"] = json!(dl / 1000);
            }
        }
        if let Some(up) = limits.upload_limit {
            args["uploadLimited"] = json!(up > 0);
            if up > 0 {
                args["uploadLimit"] = json!(up / 1000);
            }
        }
        if let Some(r) = limits.ratio_limit {
            args["seedRatioMode"] = json!(1);
            args["seedRatioLimit"] = json!(r);
        }
        if let Some(t) = limits.seeding_time_limit {
            args["seedIdleMode"] = json!(1);
            args["seedIdleLimit"] = json!(t);
        }
        self.call("torrent-set", args).await?;
        Ok(())
    }

    async fn set_torrent_flags(&self, hashes: &[String], flags: &FlagOptions) -> Result<()> {
        if flags.force_start == Some(true) {
            self.call("torrent-start-now", ids_arg(hashes)).await?;
            return Ok(());
        }
        Err(BitError::unsupported("transmission", "set_torrent_flags"))
    }

    async fn list_tags(&self) -> Result<Vec<String>> {
        let items = self.list_torrents(&ListFilter::default()).await?;
        let mut tags = Vec::new();
        for it in items {
            for tag in it.tags {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        tags.sort();
        Ok(tags)
    }

    async fn add_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        for h in hashes {
            let t = self.get_torrent(h).await?;
            let mut merged = t.tags;
            for tag in tags {
                if !merged.iter().any(|x| x.eq_ignore_ascii_case(tag)) {
                    merged.push(tag.clone());
                }
            }
            self.call("torrent-set", json!({ "ids": [h], "labels": merged }))
                .await?;
        }
        Ok(())
    }

    async fn remove_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        for h in hashes {
            let t = self.get_torrent(h).await?;
            let kept: Vec<String> = t
                .tags
                .into_iter()
                .filter(|x| !tags.iter().any(|r| r.eq_ignore_ascii_case(x)))
                .collect();
            self.call("torrent-set", json!({ "ids": [h], "labels": kept }))
                .await?;
        }
        Ok(())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let stats = self.call("session-stats", json!({})).await?;
        let sess = self
            .call("session-get", json!({}))
            .await
            .unwrap_or_default();
        let dl_lim = if sess
            .get("speed-limit-down-enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            sess.get("speed-limit-down")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                * 1000
        } else {
            0
        };
        let up_lim = if sess
            .get("speed-limit-up-enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            sess.get("speed-limit-up")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                * 1000
        } else {
            0
        };
        Ok(TransferStats {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Transmission,
            backend_version: format!(
                "Transmission {}",
                sess.get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
            ),
            webapi_version: sess
                .get("rpc-version")
                .and_then(|v| v.as_i64())
                .map(|v| format!("rpc-{v}"))
                .unwrap_or_default(),
            download_speed: stats
                .get("downloadSpeed")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            upload_speed: stats
                .get("uploadSpeed")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            downloaded_total: stats
                .pointer("/cumulative-stats/downloadedBytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            uploaded_total: stats
                .pointer("/cumulative-stats/uploadedBytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            download_limit: dl_lim,
            upload_limit: up_lim,
            alt_speed_enabled: sess
                .get("alt-speed-enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            dht_nodes: 0,
            connection_status: "connected".into(),
            free_space_bytes: sess
                .get("download-dir-free-space")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            active_torrents: stats
                .get("activeTorrentCount")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
            total_torrents: stats
                .get("torrentCount")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
        })
    }

    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        let mut args = json!({});
        if let Some(dl) = limits.download_limit {
            args["speed-limit-down-enabled"] = json!(dl > 0);
            if dl > 0 {
                args["speed-limit-down"] = json!(dl / 1000);
            }
        }
        if let Some(up) = limits.upload_limit {
            args["speed-limit-up-enabled"] = json!(up > 0);
            if up > 0 {
                args["speed-limit-up"] = json!(up / 1000);
            }
        }
        self.call("session-set", args).await?;
        Ok(())
    }

    async fn toggle_alt_speed(&self) -> Result<bool> {
        let sess = self
            .call("session-get", json!({ "fields": ["alt-speed-enabled"] }))
            .await?;
        let next = !sess
            .get("alt-speed-enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        self.call("session-set", json!({ "alt-speed-enabled": next }))
            .await?;
        Ok(next)
    }

    async fn get_preferences(&self) -> Result<PreferencesMap> {
        let v = self.call("session-get", json!({})).await?;
        Ok(serde_json::from_value(v).unwrap_or_default())
    }

    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        self.call("session-set", serde_json::to_value(prefs)?)
            .await?;
        Ok(())
    }
}

fn ids_arg(hashes: &[String]) -> Value {
    if hashes.is_empty() || (hashes.len() == 1 && hashes[0].eq_ignore_ascii_case("all")) {
        json!({})
    } else {
        json!({ "ids": hashes })
    }
}

fn convert_tr(profile: &str, it: TrTorrent) -> Torrent {
    let state = match it.status {
        0 => TorrentState::Stopped,
        1 | 2 => TorrentState::Checking,
        3 => TorrentState::QueuedDl,
        4 => TorrentState::Downloading,
        5 => TorrentState::QueuedUp,
        6 => TorrentState::Seeding,
        _ => TorrentState::Unknown,
    };
    let tracker = it
        .trackers
        .first()
        .map(|t| t.announce.clone())
        .unwrap_or_default();
    redact_torrent(Torrent {
        profile: profile.to_string(),
        backend_kind: BackendKind::Transmission,
        hash: it.hash_string.to_ascii_lowercase(),
        hash_v2: None,
        name: it.name,
        state,
        raw_state: it.status.to_string(),
        progress: it.percent_done,
        size: it.total_size,
        total_size: it.total_size,
        downloaded: it.downloaded_ever,
        uploaded: it.uploaded_ever,
        downloaded_session: 0,
        uploaded_session: 0,
        amount_left: it.total_size.saturating_sub(it.downloaded_ever),
        download_speed: it.rate_download,
        upload_speed: it.rate_upload,
        ratio: it.upload_ratio,
        eta: it.eta,
        num_seeds: it.peers_sending_to_us,
        num_leeches: it.peers_getting_from_us,
        total_seeds: it.peers_sending_to_us,
        total_leeches: it.peers_getting_from_us,
        availability: 1.0,
        priority: it.queue_position,
        category: String::new(),
        tags: it.labels,
        save_path: it.download_dir,
        download_path: String::new(),
        content_path: String::new(),
        tracker,
        private: it.is_private,
        sequential: false,
        first_last_prio: false,
        force_start: false,
        super_seeding: false,
        auto_tmm: false,
        download_limit: if it.download_limited {
            it.download_limit * 1000
        } else {
            0
        },
        upload_limit: if it.upload_limited {
            it.upload_limit * 1000
        } else {
            0
        },
        ratio_limit: it.seed_ratio_limit,
        seeding_time_limit: it.seed_idle_limit,
        inactive_seeding_time_limit: 0,
        seeding_time: it.seconds_seeding,
        time_active: it.seconds_seeding,
        added_at: it.added_date,
        completed_at: it.done_date,
        last_activity: 0,
        magnet_uri: it.magnet_link,
        comment: it.comment,
        error: it.error_string,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;
    use axum::{Json, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn handles_409_session_id_handshake_and_redacts_passkey() {
        let app = Router::new().route(
            "/transmission/rpc",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                if headers.get("X-Transmission-Session-Id").and_then(|h| h.to_str().ok())
                    != Some("sid-42")
                {
                    let mut resp_h = HeaderMap::new();
                    resp_h.insert("X-Transmission-Session-Id", "sid-42".parse().unwrap());
                    return (StatusCode::CONFLICT, resp_h, Json(json!({})));
                }
                let m = body.get("method").and_then(|v| v.as_str()).unwrap_or("");
                let args = match m {
                    "session-stats" => json!({"downloadSpeed": 1000, "uploadSpeed": 8000, "activeTorrentCount": 1, "torrentCount": 1}),
                    "session-get" => json!({"version": "4.0.6", "alt-speed-enabled": false}),
                    "torrent-get" => json!({"torrents": [{
                        "hashString": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "name": "Film.BDMV",
                        "status": 6,
                        "percentDone": 1.0,
                        "totalSize": 48000000000u64,
                        "isPrivate": true,
                        "labels": ["bd"],
                        "trackers": [{"announce": "https://pt.example.org/0123456789abcdef0123456789abcdef/announce"}]
                    }]}),
                    _ => json!({}),
                };
                (
                    StatusCode::OK,
                    HeaderMap::new(),
                    Json(json!({"result": "success", "arguments": args})),
                )
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let cl = TransmissionClient::new(TransmissionOptions {
            profile: "nas-tr".into(),
            base_url: format!("http://{addr}"),
            username: String::new(),
            password: String::new(),
            timeout_sec: 10,
            insecure_tls: false,
        })
        .unwrap();

        let st = cl.ping().await.unwrap();
        assert_eq!(st.upload_speed, 8000);
        let list = cl.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert!(!list[0].tracker.contains("0123456789abcdef"));
    }
}
