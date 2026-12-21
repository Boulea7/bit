use async_trait::async_trait;
use base64::Engine as _;
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, Capabilities, FilePriority,
    GlobalLimitOptions, LimitOptions, ListFilter, Peer, PreferencesMap, QueueAction, Result,
    Torrent, TorrentFile, TorrentState, Tracker, TransferStats,
};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Aria2Options {
    pub profile: String,
    pub base_url: String,
    pub secret: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

pub struct Aria2Client {
    opts: Aria2Options,
    endpoint: String,
    http: reqwest::Client,
    req_id: AtomicU64,
}

impl Aria2Client {
    pub fn new(opts: Aria2Options) -> Result<Self> {
        if opts.base_url.trim().is_empty() {
            return Err(BitError::invalid_input("aria2 rpc url is required"));
        }
        let mut endpoint = opts.base_url.trim_end_matches('/').to_string();
        if !endpoint.ends_with("/jsonrpc") {
            endpoint.push_str("/jsonrpc");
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
            endpoint,
            http,
            req_id: AtomicU64::new(1),
        })
    }

    async fn call(&self, method: &str, mut params: Vec<Value>) -> Result<Value> {
        if !self.opts.secret.is_empty() {
            params.insert(0, json!(format!("token:{}", self.opts.secret)));
        }
        let id = self.req_id.fetch_add(1, Ordering::Relaxed).to_string();
        let resp = self
            .http
            .post(&self.endpoint)
            .json(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .send()
            .await
            .map_err(|e| BitError::backend(format!("aria2 RPC {method}: {e}")))?;
        let body: Value = resp
            .json()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        if let Some(err) = body.get("error") {
            let msg = err
                .get("message")
                .and_then(|s| s.as_str())
                .unwrap_or("aria2 error");
            if msg.to_ascii_lowercase().contains("unauthorized") {
                return Err(BitError::auth_failed(msg));
            }
            return Err(BitError::backend(format!("aria2 RPC error: {msg}")));
        }
        Ok(body.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn resolve_gid(&self, hash_or_gid: &str) -> String {
        let mut all = Vec::new();
        for (m, p) in [
            ("aria2.tellActive", vec![]),
            ("aria2.tellWaiting", vec![json!(0), json!(1000)]),
            ("aria2.tellStopped", vec![json!(0), json!(1000)]),
        ] {
            if let Ok(v) = self.call(m, p).await
                && let Some(arr) = v.as_array()
            {
                all.extend(arr.iter().cloned());
            }
        }
        for s in all {
            let gid = s.get("gid").and_then(|v| v.as_str()).unwrap_or_default();
            let ih = s
                .get("infoHash")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if gid.eq_ignore_ascii_case(hash_or_gid)
                || (!ih.is_empty() && ih.eq_ignore_ascii_case(hash_or_gid))
            {
                return gid.to_string();
            }
        }
        hash_or_gid.to_string()
    }
}

#[async_trait]
impl Backend for Aria2Client {
    fn name(&self) -> &str {
        &self.opts.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Aria2
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: false,
            global_limits: true,
            per_torrent_limits: true,
            preferences: true,
            ..Default::default()
        }
    }

    async fn list_torrents(&self, f: &ListFilter) -> Result<Vec<Torrent>> {
        let mut raw = Vec::new();
        let active = self.call("aria2.tellActive", vec![]).await?;
        if let Some(a) = active.as_array() {
            raw.extend(a.iter().cloned());
        }
        if let Ok(w) = self
            .call("aria2.tellWaiting", vec![json!(0), json!(1000)])
            .await
            && let Some(a) = w.as_array()
        {
            raw.extend(a.iter().cloned());
        }
        if let Ok(s) = self
            .call("aria2.tellStopped", vec![json!(0), json!(1000)])
            .await
            && let Some(a) = s.as_array()
        {
            raw.extend(a.iter().cloned());
        }
        let mut out = Vec::with_capacity(raw.len());
        for st in raw {
            let t = convert_aria2(&self.opts.profile, &st);
            if !f.hashes.is_empty() {
                let gid = st.get("gid").and_then(|v| v.as_str()).unwrap_or_default();
                if !f
                    .hashes
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case(&t.hash) || h.eq_ignore_ascii_case(gid))
                {
                    continue;
                }
            }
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
        let mut aopts = serde_json::Map::new();
        if let Some(sp) = opts.save_path
            && !sp.is_empty()
        {
            aopts.insert("dir".into(), json!(sp));
        }
        if opts.paused {
            aopts.insert("pause".into(), json!("true"));
        }
        if let Some(dl) = opts.download_limit
            && dl > 0
        {
            aopts.insert("max-download-limit".into(), json!(dl.to_string()));
        }
        if let Some(up) = opts.upload_limit
            && up > 0
        {
            aopts.insert("max-upload-limit".into(), json!(up.to_string()));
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
            self.call(
                "aria2.addTorrent",
                vec![
                    json!(base64::engine::general_purpose::STANDARD.encode(b)),
                    json!([]),
                    Value::Object(aopts),
                ],
            )
            .await?
        } else if let Some(src) = opts.source {
            self.call("aria2.addUri", vec![json!([src]), Value::Object(aopts)])
                .await?
        } else {
            return Err(BitError::invalid_input("source or torrent_bytes required"));
        };
        Ok(AddResult {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Aria2,
            hash: res.as_str().unwrap_or_default().to_string(),
            name: String::new(),
            private: false,
            routed_by: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            let gid = self.resolve_gid(h).await;
            self.call("aria2.unpause", vec![json!(gid)]).await?;
        }
        Ok(())
    }
    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            let gid = self.resolve_gid(h).await;
            self.call("aria2.pause", vec![json!(gid)]).await?;
        }
        Ok(())
    }
    async fn remove_torrents(&self, hashes: &[String], _delete_files: bool) -> Result<()> {
        for h in hashes {
            let gid = self.resolve_gid(h).await;
            if self
                .call("aria2.forceRemove", vec![json!(gid)])
                .await
                .is_err()
            {
                let _ = self
                    .call("aria2.removeDownloadResult", vec![json!(gid)])
                    .await;
            }
        }
        Ok(())
    }
    async fn recheck_torrents(&self, _hashes: &[String]) -> Result<()> {
        Err(BitError::unsupported("aria2", "recheck_torrents"))
    }
    async fn reannounce_torrents(&self, _hashes: &[String]) -> Result<()> {
        Err(BitError::unsupported("aria2", "reannounce_torrents"))
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        let gid = self.resolve_gid(hash).await;
        let st = self.call("aria2.tellStatus", vec![json!(gid)]).await?;
        Ok(st
            .get("files")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, f)| {
                let len = parse_u64(f.get("length"));
                let done = parse_u64(f.get("completedLength"));
                TorrentFile {
                    index: i,
                    path: f
                        .get("path")
                        .and_then(|s| s.as_str())
                        .unwrap_or_default()
                        .into(),
                    size: len,
                    progress: if len > 0 {
                        done as f64 / len as f64
                    } else {
                        0.0
                    },
                    priority: if f.get("selected").and_then(|s| s.as_str()) == Some("false") {
                        FilePriority::Skip
                    } else {
                        FilePriority::Normal
                    },
                    availability: 1.0,
                    is_seed: done >= len,
                }
            })
            .collect())
    }

    async fn set_file_priority(
        &self,
        _hash: &str,
        _indices: &[usize],
        _p: FilePriority,
    ) -> Result<()> {
        Err(BitError::unsupported("aria2", "set_file_priority"))
    }

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        let gid = self.resolve_gid(hash).await;
        let st = self.call("aria2.tellStatus", vec![json!(gid)]).await?;
        let mut out = Vec::new();
        if let Some(tiers) = st
            .pointer("/bittorrent/announceList")
            .and_then(|v| v.as_array())
        {
            for (tier_idx, tier) in tiers.iter().enumerate() {
                if let Some(urls) = tier.as_array() {
                    for u in urls {
                        if let Some(s) = u.as_str() {
                            out.push(Tracker {
                                url: bit_core::redact::redact_url(s),
                                status: "working".into(),
                                tier: tier_idx as i32,
                                num_peers: 0,
                                num_seeds: 0,
                                num_leeches: 0,
                                num_downloaded: 0,
                                message: String::new(),
                            });
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        let gid = self.resolve_gid(hash).await;
        let resp = self.call("aria2.getPeers", vec![json!(gid)]).await?;
        Ok(resp
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|p| Peer {
                address: p
                    .get("ip")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                port: parse_u64(p.get("port")) as u16,
                client: p
                    .get("peerId")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                country: String::new(),
                progress: if p.get("seeder").and_then(|s| s.as_str()) == Some("true") {
                    1.0
                } else {
                    0.0
                },
                download_speed: parse_u64(p.get("downloadSpeed")),
                upload_speed: parse_u64(p.get("uploadSpeed")),
                downloaded: 0,
                uploaded: 0,
                flags: if p.get("peerChoking").and_then(|s| s.as_str()) == Some("true") {
                    "C".into()
                } else {
                    "D".into()
                },
                connection: "TCP".into(),
                relevance: 0.0,
            })
            .collect())
    }

    async fn get_piece_states(&self, hash: &str) -> Result<Vec<u8>> {
        let gid = self.resolve_gid(hash).await;
        let st = self.call("aria2.tellStatus", vec![json!(gid)]).await?;
        let count = parse_u64(st.get("numPieces")) as usize;
        let hex_bf = st.get("bitfield").and_then(|s| s.as_str()).unwrap_or("");
        let bytes = hex::decode(hex_bf).unwrap_or_default();
        let mut states = Vec::with_capacity(count);
        for i in 0..count {
            let byte = bytes.get(i / 8).copied().unwrap_or(0);
            let have = (byte & (0x80 >> (i % 8))) != 0;
            states.push(if have { 2 } else { 0 });
        }
        Ok(states)
    }

    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        let (pos, how) = match action {
            QueueAction::Top => (0, "POS_SET"),
            QueueAction::Up => (-1, "POS_CUR"),
            QueueAction::Down => (1, "POS_CUR"),
            QueueAction::Bottom => (0, "POS_END"),
        };
        for h in hashes {
            let gid = self.resolve_gid(h).await;
            self.call(
                "aria2.changePosition",
                vec![json!(gid), json!(pos), json!(how)],
            )
            .await?;
        }
        Ok(())
    }

    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        let mut opts = serde_json::Map::new();
        if let Some(dl) = limits.download_limit {
            opts.insert("max-download-limit".into(), json!(dl.to_string()));
        }
        if let Some(up) = limits.upload_limit {
            opts.insert("max-upload-limit".into(), json!(up.to_string()));
        }
        for h in hashes {
            let gid = self.resolve_gid(h).await;
            self.call(
                "aria2.changeOption",
                vec![json!(gid), Value::Object(opts.clone())],
            )
            .await?;
        }
        Ok(())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let gs = self.call("aria2.getGlobalStat", vec![]).await?;
        let ver = self
            .call("aria2.getVersion", vec![])
            .await
            .unwrap_or_default();
        let active = parse_u64(gs.get("numActive")) as usize;
        let waiting = parse_u64(gs.get("numWaiting")) as usize;
        let stopped = parse_u64(gs.get("numStopped")) as usize;
        Ok(TransferStats {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Aria2,
            backend_version: format!(
                "aria2 {}",
                ver.get("version")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
            ),
            webapi_version: "jsonrpc-2.0".into(),
            download_speed: parse_u64(gs.get("downloadSpeed")),
            upload_speed: parse_u64(gs.get("uploadSpeed")),
            downloaded_total: 0,
            uploaded_total: 0,
            download_limit: 0,
            upload_limit: 0,
            alt_speed_enabled: false,
            dht_nodes: 0,
            connection_status: "connected".into(),
            free_space_bytes: 0,
            active_torrents: active,
            total_torrents: active + waiting + stopped,
        })
    }

    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        let mut opts = serde_json::Map::new();
        if let Some(dl) = limits.download_limit {
            opts.insert("max-overall-download-limit".into(), json!(dl.to_string()));
        }
        if let Some(up) = limits.upload_limit {
            opts.insert("max-overall-upload-limit".into(), json!(up.to_string()));
        }
        self.call("aria2.changeGlobalOption", vec![Value::Object(opts)])
            .await?;
        Ok(())
    }

    async fn get_preferences(&self) -> Result<PreferencesMap> {
        let v = self.call("aria2.getGlobalOption", vec![]).await?;
        let mut prefs: PreferencesMap = serde_json::from_value(v).unwrap_or_default();
        // Expose canonical qBittorrent-compatible keys alongside native aria2 options for unified Web UI / presets.
        if let Some(dir) = prefs.get("dir").cloned() {
            prefs.entry("save_path".into()).or_insert(dir);
        }
        if let Some(dl) = prefs
            .get("max-overall-download-limit")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<i64>().ok())
        {
            prefs.entry("dl_limit".into()).or_insert(json!(dl));
        }
        if let Some(up) = prefs
            .get("max-overall-upload-limit")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<i64>().ok())
        {
            prefs.entry("up_limit".into()).or_insert(json!(up));
        }
        if let Some(con) = prefs
            .get("max-concurrent-downloads")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<i64>().ok())
        {
            prefs
                .entry("max_active_downloads".into())
                .or_insert(json!(con));
        }
        Ok(prefs)
    }
    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        let mut opts = serde_json::Map::new();
        for (k, v) in prefs {
            match k.as_str() {
                "save_path" => {
                    if let Some(s) = v.as_str()
                        && !s.is_empty()
                    {
                        opts.insert("dir".into(), json!(s));
                    }
                }
                "dl_limit" => {
                    if let Some(n) = v.as_i64() {
                        opts.insert(
                            "max-overall-download-limit".into(),
                            json!(n.max(0).to_string()),
                        );
                    }
                }
                "up_limit" => {
                    if let Some(n) = v.as_i64() {
                        opts.insert(
                            "max-overall-upload-limit".into(),
                            json!(n.max(0).to_string()),
                        );
                    }
                }
                "max_active_downloads" => {
                    if let Some(n) = v.as_i64()
                        && n > 0
                    {
                        opts.insert("max-concurrent-downloads".into(), json!(n.to_string()));
                    }
                }
                "max_connec_per_torrent" => {
                    if let Some(n) = v.as_i64()
                        && n > 0
                    {
                        opts.insert("bt-max-peers".into(), json!(n.to_string()));
                    }
                }
                "dht"
                | "pex"
                | "lsd"
                | "preallocate_all"
                | "alt_dl_limit"
                | "alt_up_limit"
                | "temp_path"
                | "auto_tmm_enabled"
                | "listen_port"
                | "max_active_uploads"
                | "max_active_torrents"
                | "max_connec"
                | "max_uploads"
                | "max_uploads_per_torrent" => {
                    // Ignore non-aria2 runtime keys cleanly so cross-backend presets succeed.
                }
                _ => {
                    let s = match v {
                        Value::String(s) => s,
                        other => other.to_string(),
                    };
                    opts.insert(k, Value::String(s));
                }
            }
        }
        if !opts.is_empty() {
            self.call("aria2.changeGlobalOption", vec![Value::Object(opts)])
                .await?;
        }
        Ok(())
    }
}

fn parse_u64(v: Option<&Value>) -> u64 {
    v.and_then(|x| {
        x.as_u64()
            .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
    })
    .unwrap_or(0)
}

fn convert_aria2(profile: &str, st: &Value) -> Torrent {
    let mut total = parse_u64(st.get("totalLength"));
    if total == 0
        && let Some(files) = st.get("files").and_then(|v| v.as_array())
    {
        total = files.iter().map(|f| parse_u64(f.get("length"))).sum();
    }
    let done = parse_u64(st.get("completedLength"));
    let up = parse_u64(st.get("uploadLength"));
    let raw_state = st
        .get("status")
        .and_then(|s| s.as_str())
        .unwrap_or("unknown");
    let state = match raw_state {
        "active" => {
            if total > 0 && done >= total {
                TorrentState::Seeding
            } else {
                TorrentState::Downloading
            }
        }
        "waiting" => TorrentState::QueuedDl,
        "paused" => TorrentState::Paused,
        "complete" => TorrentState::Seeding,
        "error" => TorrentState::Error,
        "removed" => TorrentState::Stopped,
        _ => TorrentState::Unknown,
    };
    let gid = st.get("gid").and_then(|s| s.as_str()).unwrap_or_default();
    let ih = st
        .get("infoHash")
        .and_then(|s| s.as_str())
        .unwrap_or_default();
    let name = st
        .pointer("/bittorrent/info/name")
        .and_then(|s| s.as_str())
        .or_else(|| st.pointer("/files/0/path").and_then(|s| s.as_str()))
        .unwrap_or(gid);
    Torrent {
        profile: profile.to_string(),
        backend_kind: BackendKind::Aria2,
        hash: if ih.is_empty() {
            gid.to_string()
        } else {
            ih.to_ascii_lowercase()
        },
        hash_v2: None,
        name: name.to_string(),
        state,
        raw_state: raw_state.into(),
        progress: if total > 0 {
            done as f64 / total as f64
        } else {
            0.0
        },
        size: total,
        total_size: total,
        downloaded: done,
        uploaded: up,
        downloaded_session: 0,
        uploaded_session: 0,
        amount_left: total.saturating_sub(done),
        download_speed: parse_u64(st.get("downloadSpeed")),
        upload_speed: parse_u64(st.get("uploadSpeed")),
        ratio: if done > 0 {
            up as f64 / done as f64
        } else {
            0.0
        },
        eta: -1,
        num_seeds: parse_u64(st.get("numSeeders")) as i64,
        num_leeches: 0,
        total_seeds: 0,
        total_leeches: 0,
        availability: 1.0,
        priority: 0,
        category: String::new(),
        tags: Vec::new(),
        save_path: st
            .get("dir")
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .into(),
        download_path: String::new(),
        content_path: String::new(),
        tracker: String::new(),
        private: false,
        sequential: false,
        first_last_prio: false,
        force_start: false,
        super_seeding: false,
        auto_tmm: false,
        download_limit: 0,
        upload_limit: 0,
        ratio_limit: 0.0,
        seeding_time_limit: 0,
        inactive_seeding_time_limit: 0,
        seeding_time: 0,
        time_active: 0,
        added_at: 0,
        completed_at: 0,
        last_activity: 0,
        magnet_uri: String::new(),
        comment: String::new(),
        error: st
            .get("errorMessage")
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::{Json, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn enforces_rpc_secret_and_lists_aria2_tasks() {
        let app = Router::new().route(
            "/jsonrpc",
            post(|Json(req): Json<Value>| async move {
                let id = req["id"].clone();
                let method = req["method"].as_str().unwrap_or("");
                let token_ok = req["params"][0].as_str() == Some("token:aria-secret");
                if !token_ok {
                    return Json(json!({
                        "id": id, "jsonrpc": "2.0",
                        "error": { "code": 1, "message": "Unauthorized" }
                    }));
                }
                let result = match method {
                    "aria2.getVersion" => json!({ "version": "1.37.0" }),
                    "aria2.getGlobalStat" => json!({
                        "downloadSpeed": "1048576",
                        "uploadSpeed": "262144",
                        "numActive": "1",
                        "numWaiting": "0",
                        "numStopped": "0"
                    }),
                    "aria2.tellActive" => json!([{
                        "gid": "2089b05ecca3d829",
                        "status": "active",
                        "totalLength": "2000000",
                        "completedLength": "1000000",
                        "uploadLength": "250000",
                        "downloadSpeed": "1048576",
                        "uploadSpeed": "262144",
                        "infoHash": "abcd1234abcd1234abcd1234abcd1234abcd1234",
                        "dir": "/tmp/aria2",
                        "bittorrent": { "info": { "name": "Ubuntu.Server.ISO" } }
                    }]),
                    "aria2.tellWaiting" | "aria2.tellStopped" => json!([]),
                    "aria2.addUri" => json!("newgid01"),
                    _ => json!("OK"),
                };
                Json(json!({ "id": id, "jsonrpc": "2.0", "result": result }))
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = Aria2Client::new(Aria2Options {
            profile: "aria".into(),
            base_url: format!("http://{addr}/jsonrpc"),
            secret: "aria-secret".into(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();

        let stats = client.get_transfer_stats().await.unwrap();
        assert_eq!(stats.backend_version, "aria2 1.37.0");
        assert_eq!(stats.download_speed, 1_048_576);
        let list = client.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Ubuntu.Server.ISO");

        // Auth failure check
        let bad = Aria2Client::new(Aria2Options {
            profile: "aria-bad".into(),
            base_url: format!("http://{addr}/jsonrpc"),
            secret: "wrong".into(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();
        let err = bad.get_transfer_stats().await.unwrap_err();
        assert_eq!(err.code, bit_core::ErrorCode::AuthFailed);
    }
}
