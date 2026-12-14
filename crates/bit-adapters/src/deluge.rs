use async_trait::async_trait;
use base64::Engine as _;
use bit_core::redact::{redact_torrent, redact_url};
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, Capabilities, Category, FilePriority,
    FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter, Peer, PreferencesMap, QueueAction,
    Result, Torrent, TorrentFile, TorrentState, Tracker, TransferStats,
};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct DelugeOptions {
    pub profile: String,
    pub base_url: String,
    pub password: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

pub struct DelugeClient {
    opts: DelugeOptions,
    endpoint: String,
    http: reqwest::Client,
    req_id: AtomicI64,
    logged_in: Arc<Mutex<bool>>,
}

impl DelugeClient {
    pub fn new(opts: DelugeOptions) -> Result<Self> {
        if opts.base_url.trim().is_empty() {
            return Err(BitError::invalid_input("deluge url is required"));
        }
        let mut endpoint = opts.base_url.trim_end_matches('/').to_string();
        if !endpoint.ends_with("/json") {
            endpoint.push_str("/json");
        }
        let timeout = if opts.timeout_sec == 0 {
            20
        } else {
            opts.timeout_sec
        };
        let http = reqwest::Client::builder()
            .cookie_store(true)
            .timeout(Duration::from_secs(timeout))
            .danger_accept_invalid_certs(opts.insecure_tls)
            .user_agent("bit/0.2")
            .build()
            .map_err(|e| BitError::backend(e.to_string()))?;
        Ok(Self {
            opts,
            endpoint,
            http,
            req_id: AtomicI64::new(1),
            logged_in: Arc::new(Mutex::new(false)),
        })
    }

    async fn raw_call(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.req_id.fetch_add(1, Ordering::Relaxed);
        let resp = self
            .http
            .post(&self.endpoint)
            .json(&json!({ "id": id, "method": method, "params": params }))
            .send()
            .await
            .map_err(|e| BitError::backend(format!("deluge RPC {method}: {e}")))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        if !status.is_success() {
            return Err(BitError::backend(format!(
                "deluge HTTP {}",
                status.as_u16()
            )));
        }
        if let Some(err) = body.get("error").filter(|v| !v.is_null()) {
            return Err(BitError::backend(format!("deluge RPC error: {err}")));
        }
        Ok(body.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        {
            let mut logged = self.logged_in.lock().await;
            if !*logged {
                let ok = self
                    .raw_call("auth.login", json!([self.opts.password]))
                    .await?;
                if ok.as_bool() != Some(true) {
                    return Err(BitError::auth_failed("deluge login rejected password"));
                }
                *logged = true;
            }
        }
        self.raw_call(method, params).await
    }
}

const DELUGE_FIELDS: &[&str] = &[
    "hash",
    "name",
    "state",
    "progress",
    "total_size",
    "total_done",
    "total_uploaded",
    "download_payload_rate",
    "upload_payload_rate",
    "ratio",
    "eta",
    "num_seeds",
    "num_peers",
    "queue",
    "label",
    "save_path",
    "private",
    "comment",
    "time_added",
    "seeding_time",
    "max_download_speed",
    "max_upload_speed",
    "stop_ratio",
    "trackers",
];

#[async_trait]
impl Backend for DelugeClient {
    fn name(&self) -> &str {
        &self.opts.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Deluge
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: true,
            file_priority: true,
            sequential: true,
            first_last_prio: true,
            super_seeding: true,
            categories: true,
            queue_priority: true,
            per_torrent_limits: true,
            share_limits: true,
            global_limits: true,
            tracker_management: true,
            peers_inspect: true,
            move_location: true,
            recheck: true,
            reannounce: true,
            preferences: true,
            ..Default::default()
        }
    }

    async fn list_torrents(&self, f: &ListFilter) -> Result<Vec<Torrent>> {
        let mut dict = serde_json::Map::new();
        if !f.hashes.is_empty() {
            dict.insert("id".into(), json!(f.hashes));
        }
        if let Some(cat) = &f.category
            && !cat.is_empty()
        {
            dict.insert("label".into(), json!(cat));
        }
        let val = self
            .call(
                "core.get_torrents_status",
                json!([Value::Object(dict), DELUGE_FIELDS]),
            )
            .await?;
        let Some(map) = val.as_object() else {
            return Ok(Vec::new());
        };
        let mut out = Vec::with_capacity(map.len());
        for (h, v) in map {
            let raw_state = v.get("state").and_then(|s| s.as_str()).unwrap_or_default();
            let state = match raw_state.to_ascii_lowercase().as_str() {
                "downloading" => TorrentState::Downloading,
                "seeding" => TorrentState::Seeding,
                "paused" => TorrentState::Paused,
                "checking" => TorrentState::Checking,
                "queued" => TorrentState::QueuedDl,
                "moving" => TorrentState::Moving,
                "error" => TorrentState::Error,
                _ => TorrentState::Unknown,
            };
            let tracker = v
                .get("trackers")
                .and_then(|t| t.as_array())
                .and_then(|a| a.first())
                .and_then(|o| o.get("url"))
                .and_then(|s| s.as_str())
                .unwrap_or_default();
            let size = v.get("total_size").and_then(|n| n.as_u64()).unwrap_or(0);
            let done = v.get("total_done").and_then(|n| n.as_u64()).unwrap_or(0);
            let t = redact_torrent(Torrent {
                profile: self.opts.profile.clone(),
                backend_kind: BackendKind::Deluge,
                hash: v
                    .get("hash")
                    .and_then(|s| s.as_str())
                    .unwrap_or(h)
                    .to_ascii_lowercase(),
                hash_v2: None,
                name: v
                    .get("name")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                state,
                raw_state: raw_state.into(),
                progress: v.get("progress").and_then(|n| n.as_f64()).unwrap_or(0.0) / 100.0,
                size,
                total_size: size,
                downloaded: done,
                uploaded: v
                    .get("total_uploaded")
                    .and_then(|n| n.as_u64())
                    .unwrap_or(0),
                downloaded_session: 0,
                uploaded_session: 0,
                amount_left: size.saturating_sub(done),
                download_speed: v
                    .get("download_payload_rate")
                    .and_then(|n| n.as_u64())
                    .unwrap_or(0),
                upload_speed: v
                    .get("upload_payload_rate")
                    .and_then(|n| n.as_u64())
                    .unwrap_or(0),
                ratio: v.get("ratio").and_then(|n| n.as_f64()).unwrap_or(0.0),
                eta: v.get("eta").and_then(|n| n.as_i64()).unwrap_or(-1),
                num_seeds: v.get("num_seeds").and_then(|n| n.as_i64()).unwrap_or(0),
                num_leeches: v.get("num_peers").and_then(|n| n.as_i64()).unwrap_or(0),
                total_seeds: 0,
                total_leeches: 0,
                availability: 1.0,
                priority: v.get("queue").and_then(|n| n.as_i64()).unwrap_or(0),
                category: v
                    .get("label")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                tags: Vec::new(),
                save_path: v
                    .get("save_path")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                download_path: String::new(),
                content_path: String::new(),
                tracker: tracker.into(),
                private: v.get("private").and_then(|b| b.as_bool()).unwrap_or(false),
                sequential: false,
                first_last_prio: false,
                force_start: false,
                super_seeding: false,
                auto_tmm: false,
                download_limit: (v
                    .get("max_download_speed")
                    .and_then(|n| n.as_f64())
                    .unwrap_or(-1.0)
                    * 1024.0) as i64,
                upload_limit: (v
                    .get("max_upload_speed")
                    .and_then(|n| n.as_f64())
                    .unwrap_or(-1.0)
                    * 1024.0) as i64,
                ratio_limit: v.get("stop_ratio").and_then(|n| n.as_f64()).unwrap_or(0.0),
                seeding_time_limit: 0,
                inactive_seeding_time_limit: 0,
                seeding_time: v.get("seeding_time").and_then(|n| n.as_i64()).unwrap_or(0),
                time_active: 0,
                added_at: v.get("time_added").and_then(|n| n.as_f64()).unwrap_or(0.0) as i64,
                completed_at: 0,
                last_activity: 0,
                magnet_uri: String::new(),
                comment: v
                    .get("comment")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                error: String::new(),
            });
            if let Some(q) = &f.query
                && !q.is_empty()
                && !t
                    .name
                    .to_ascii_lowercase()
                    .contains(&q.to_ascii_lowercase())
            {
                continue;
            }
            out.push(t);
        }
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
        let mut dopts = json!({ "add_paused": opts.paused });
        if let Some(sp) = opts.save_path
            && !sp.is_empty()
        {
            dopts["download_location"] = json!(sp);
        }
        if opts.sequential {
            dopts["sequential_download"] = json!(true);
        }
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

        let res = if let Some(b) = raw_bytes {
            let name = opts.filename.unwrap_or_else(|| "upload.torrent".into());
            self.call(
                "core.add_torrent_file",
                json!([
                    name,
                    base64::engine::general_purpose::STANDARD.encode(b),
                    dopts
                ]),
            )
            .await?
        } else if let Some(src) = &opts.source {
            if src.to_ascii_lowercase().starts_with("magnet:?") {
                self.call("core.add_torrent_magnet", json!([src, dopts]))
                    .await?
            } else {
                self.call("core.add_torrent_url", json!([src, dopts]))
                    .await?
            }
        } else {
            return Err(BitError::invalid_input("source or torrent_bytes required"));
        };
        let hash = res.as_str().unwrap_or_default().to_ascii_lowercase();
        if let Some(cat) = opts.category
            && !cat.is_empty()
            && !hash.is_empty()
        {
            let _ = self.set_category(std::slice::from_ref(&hash), &cat).await;
        }
        Ok(AddResult {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Deluge,
            hash,
            name: String::new(),
            private: false,
            routed_by: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("core.resume_torrent", json!([hashes])).await?;
        Ok(())
    }
    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("core.pause_torrent", json!([hashes])).await?;
        Ok(())
    }
    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        self.call("core.remove_torrents", json!([hashes, delete_files]))
            .await?;
        Ok(())
    }
    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("core.force_recheck", json!([hashes])).await?;
        Ok(())
    }
    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        self.call("core.force_reannounce", json!([hashes])).await?;
        Ok(())
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        let v = self
            .call(
                "core.get_torrent_status",
                json!([hash, ["files", "file_progress", "file_priorities"]]),
            )
            .await?;
        let files = v
            .get("files")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let progs = v
            .get("file_progress")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let prios = v
            .get("file_priorities")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(files
            .into_iter()
            .enumerate()
            .map(|(i, f)| TorrentFile {
                index: f.get("index").and_then(|x| x.as_u64()).unwrap_or(i as u64) as usize,
                path: f
                    .get("path")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .into(),
                size: f.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
                progress: progs.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0),
                priority: match prios.get(i).and_then(|x| x.as_i64()).unwrap_or(4) {
                    0 => FilePriority::Skip,
                    5 | 7 => FilePriority::High,
                    _ => FilePriority::Normal,
                },
                availability: 1.0,
                is_seed: false,
            })
            .collect())
    }

    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        let files = self.get_files(hash).await?;
        let mut prios: Vec<i32> = files
            .iter()
            .map(|f| {
                if f.priority == FilePriority::Skip {
                    0
                } else {
                    4
                }
            })
            .collect();
        let val = match priority {
            FilePriority::Skip => 0,
            FilePriority::High | FilePriority::Max => 7,
            FilePriority::Normal => 4,
        };
        for &idx in file_indices {
            if idx < prios.len() {
                prios[idx] = val;
            }
        }
        self.call(
            "core.set_torrent_options",
            json!([[hash], { "file_priorities": prios }]),
        )
        .await?;
        Ok(())
    }

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        let v = self
            .call("core.get_torrent_status", json!([hash, ["trackers"]]))
            .await?;
        let list = v
            .get("trackers")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .into_iter()
            .map(|tr| Tracker {
                url: redact_url(tr.get("url").and_then(|s| s.as_str()).unwrap_or_default()),
                status: "working".into(),
                tier: tr.get("tier").and_then(|n| n.as_i64()).unwrap_or(0) as i32,
                num_peers: 0,
                num_seeds: 0,
                num_leeches: 0,
                num_downloaded: 0,
                message: String::new(),
            })
            .collect())
    }

    async fn add_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        let v = self
            .call("core.get_torrent_status", json!([hash, ["trackers"]]))
            .await?;
        let mut list = v
            .get("trackers")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let next_tier = list.len();
        for (offset, u) in urls.iter().enumerate() {
            list.push(json!({ "url": u, "tier": next_tier + offset }));
        }
        self.call("core.set_torrent_trackers", json!([hash, list]))
            .await?;
        Ok(())
    }

    async fn edit_tracker(&self, hash: &str, orig_url: &str, new_url: &str) -> Result<()> {
        let v = self
            .call("core.get_torrent_status", json!([hash, ["trackers"]]))
            .await?;
        let mut list = v
            .get("trackers")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        for item in &mut list {
            let cur = item.get("url").and_then(|s| s.as_str()).unwrap_or("");
            if cur == orig_url || redact_url(cur) == orig_url {
                item["url"] = json!(new_url);
            }
        }
        self.call("core.set_torrent_trackers", json!([hash, list]))
            .await?;
        Ok(())
    }

    async fn remove_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        let v = self
            .call("core.get_torrent_status", json!([hash, ["trackers"]]))
            .await?;
        let mut list = v
            .get("trackers")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        list.retain(|item| {
            let cur = item.get("url").and_then(|s| s.as_str()).unwrap_or("");
            !urls.iter().any(|u| u == cur || u == &redact_url(cur))
        });
        self.call("core.set_torrent_trackers", json!([hash, list]))
            .await?;
        Ok(())
    }

    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        let v = self
            .call("core.get_torrent_status", json!([hash, ["peers"]]))
            .await?;
        let list = v
            .get("peers")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .into_iter()
            .map(|p| Peer {
                address: p
                    .get("ip")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                port: 0,
                client: p
                    .get("client")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                country: p
                    .get("country")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                progress: p.get("progress").and_then(|n| n.as_f64()).unwrap_or(0.0),
                download_speed: p.get("down_speed").and_then(|n| n.as_u64()).unwrap_or(0),
                upload_speed: p.get("up_speed").and_then(|n| n.as_u64()).unwrap_or(0),
                downloaded: 0,
                uploaded: 0,
                flags: String::new(),
                connection: String::new(),
                relevance: 0.0,
            })
            .collect())
    }

    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        self.call("core.move_storage", json!([hashes, location]))
            .await?;
        Ok(())
    }

    async fn rename_file(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        let files = self.get_files(hash).await?;
        let idx = files
            .iter()
            .find(|f| f.path == old_path)
            .map(|f| f.index)
            .ok_or_else(|| BitError::not_found("file", old_path))?;
        self.call("core.rename_files", json!([hash, [[idx, new_path]]]))
            .await?;
        Ok(())
    }

    async fn rename_folder(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.call("core.rename_folder", json!([hash, old_path, new_path]))
            .await?;
        Ok(())
    }

    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        let m = match action {
            QueueAction::Top => "core.queue_top",
            QueueAction::Up => "core.queue_up",
            QueueAction::Down => "core.queue_down",
            QueueAction::Bottom => "core.queue_bottom",
        };
        self.call(m, json!([hashes])).await?;
        Ok(())
    }

    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        let mut opts = serde_json::Map::new();
        if let Some(dl) = limits.download_limit {
            opts.insert("max_download_speed".into(), json!(dl as f64 / 1024.0));
        }
        if let Some(up) = limits.upload_limit {
            opts.insert("max_upload_speed".into(), json!(up as f64 / 1024.0));
        }
        if let Some(r) = limits.ratio_limit {
            opts.insert("stop_at_ratio".into(), json!(true));
            opts.insert("stop_ratio".into(), json!(r));
        }
        self.call(
            "core.set_torrent_options",
            json!([hashes, Value::Object(opts)]),
        )
        .await?;
        Ok(())
    }

    async fn set_torrent_flags(&self, hashes: &[String], flags: &FlagOptions) -> Result<()> {
        let mut opts = serde_json::Map::new();
        if let Some(v) = flags.sequential {
            opts.insert("sequential_download".into(), json!(v));
        }
        if let Some(v) = flags.first_last_prio {
            opts.insert("prioritize_first_last_pieces".into(), json!(v));
        }
        if let Some(v) = flags.super_seeding {
            opts.insert("super_seeding".into(), json!(v));
        }
        self.call(
            "core.set_torrent_options",
            json!([hashes, Value::Object(opts)]),
        )
        .await?;
        Ok(())
    }

    async fn list_categories(&self) -> Result<Vec<Category>> {
        let v = self.call("label.get_labels", json!([])).await?;
        Ok(v.as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| {
                s.as_str().map(|n| Category {
                    name: n.into(),
                    save_path: String::new(),
                    download_path: String::new(),
                })
            })
            .collect())
    }
    async fn create_category(&self, name: &str, _save_path: &str) -> Result<()> {
        self.call("label.add", json!([name])).await?;
        Ok(())
    }
    async fn remove_categories(&self, names: &[String]) -> Result<()> {
        for n in names {
            self.call("label.remove", json!([n])).await?;
        }
        Ok(())
    }
    async fn set_category(&self, hashes: &[String], category: &str) -> Result<()> {
        for h in hashes {
            self.call("label.set_torrent", json!([h, category])).await?;
        }
        Ok(())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let v = self
            .call(
                "core.get_session_status",
                json!([[
                    "payload_download_rate",
                    "payload_upload_rate",
                    "total_download",
                    "total_upload",
                    "dht_nodes"
                ]]),
            )
            .await?;
        Ok(TransferStats {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Deluge,
            backend_version: "Deluge Web RPC".into(),
            webapi_version: String::new(),
            download_speed: v
                .get("payload_download_rate")
                .and_then(|n| n.as_f64())
                .unwrap_or(0.0) as u64,
            upload_speed: v
                .get("payload_upload_rate")
                .and_then(|n| n.as_f64())
                .unwrap_or(0.0) as u64,
            downloaded_total: v
                .get("total_download")
                .and_then(|n| n.as_u64())
                .unwrap_or(0),
            uploaded_total: v.get("total_upload").and_then(|n| n.as_u64()).unwrap_or(0),
            download_limit: 0,
            upload_limit: 0,
            alt_speed_enabled: false,
            dht_nodes: v.get("dht_nodes").and_then(|n| n.as_u64()).unwrap_or(0),
            connection_status: "connected".into(),
            free_space_bytes: 0,
            active_torrents: 0,
            total_torrents: 0,
        })
    }

    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        let mut cfg = serde_json::Map::new();
        if let Some(dl) = limits.download_limit {
            cfg.insert("max_download_speed".into(), json!(dl as f64 / 1024.0));
        }
        if let Some(up) = limits.upload_limit {
            cfg.insert("max_upload_speed".into(), json!(up as f64 / 1024.0));
        }
        self.call("core.set_config", json!([Value::Object(cfg)]))
            .await?;
        Ok(())
    }

    async fn get_preferences(&self) -> Result<PreferencesMap> {
        let v = self.call("core.get_config", json!([])).await?;
        Ok(serde_json::from_value(v).unwrap_or_default())
    }
    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        self.call("core.set_config", json!([prefs])).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, header};
    use axum::response::IntoResponse;
    use axum::routing::post;
    use axum::{Json, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn authenticates_and_handles_core_deluge_rpc() {
        let app = Router::new().route(
            "/json",
            post(|headers: HeaderMap, Json(req): Json<Value>| async move {
                let method = req["method"].as_str().unwrap_or("");
                let id = req["id"].clone();
                if method == "auth.login" {
                    let ok = req["params"][0].as_str() == Some("deluge-secret");
                    let mut resp_headers = HeaderMap::new();
                    if ok {
                        resp_headers.insert(header::SET_COOKIE, "_session_id=abc123; Path=/".parse().unwrap());
                    }
                    return (resp_headers, Json(json!({ "id": id, "result": ok, "error": null }))).into_response();
                }
                let has_cookie = headers
                    .get(header::COOKIE)
                    .and_then(|v| v.to_str().ok())
                    .map(|c| c.contains("_session_id=abc123"))
                    .unwrap_or(false);
                if !has_cookie {
                    return Json(json!({ "id": id, "result": null, "error": { "code": 1, "message": "Not authenticated" } })).into_response();
                }
                let result = match method {
                    "core.get_torrents_status" => json!({
                        "aaaabbbbccccddddeeeeffff0000111122223333": {
                            "name": "Deluge.Release.2160p",
                            "state": "Seeding",
                            "progress": 100.0,
                            "total_size": 5000000000u64,
                            "total_done": 5000000000u64,
                            "total_uploaded": 10000000000u64,
                            "download_payload_rate": 0,
                            "upload_payload_rate": 409600,
                            "ratio": 2.0,
                            "eta": 0,
                            "save_path": "/seedbox/movies",
                            "private": true,
                            "label": "movies",
                            "tracker_host": "pt.example.org"
                        }
                    }),
                    "core.add_torrent_magnet" => json!("1111222233334444555566667777888899990000"),
                    "core.pause_torrent" | "core.resume_torrent" => json!(null),
                    "daemon.info" => json!("2.1.1"),
                    "core.get_session_status" => json!({ "payload_download_rate": 0.0, "payload_upload_rate": 409600.0, "dht_nodes": 0 }),
                    _ => json!(null),
                };
                Json(json!({ "id": id, "result": result, "error": null })).into_response()
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = DelugeClient::new(DelugeOptions {
            profile: "sb-deluge".into(),
            base_url: format!("http://{addr}"),
            password: "deluge-secret".into(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();

        let list = client.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].category, "movies");
        assert!(list[0].private);

        let added = client
            .add_torrent(AddOptions {
                source: Some("magnet:?xt=urn:btih:1111222233334444555566667777888899990000".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(added.hash, "1111222233334444555566667777888899990000");
        client
            .stop_torrents(std::slice::from_ref(&added.hash))
            .await
            .unwrap();
        client.start_torrents(&[added.hash]).await.unwrap();

        // Auth failure path
        let bad = DelugeClient::new(DelugeOptions {
            profile: "bad".into(),
            base_url: format!("http://{addr}"),
            password: "wrong".into(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();
        let err = bad.list_torrents(&ListFilter::default()).await.unwrap_err();
        assert_eq!(err.code, bit_core::ErrorCode::AuthFailed);
    }
}
