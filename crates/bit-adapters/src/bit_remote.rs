use async_trait::async_trait;
use base64::Engine as _;
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, BuildInfo, Capabilities, Category,
    FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter, LogEntry, Peer,
    PeerLogEntry, PreferencesMap, QueueAction, Result, Torrent, TorrentFile, TorrentProperties,
    Tracker, TransferStats, WebSeed,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

/// HTTP client talking to a running local `bit serve` daemon's native engine endpoints.
pub struct BitRemoteClient {
    profile: String,
    base_url: String,
    auth_token: String,
    http: reqwest::Client,
}

impl BitRemoteClient {
    pub fn new(
        profile: String,
        base_url: String,
        auth_token: String,
        timeout_sec: u64,
    ) -> Result<Self> {
        let timeout = if timeout_sec == 0 { 20 } else { timeout_sec };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout))
            .user_agent("bit/0.2")
            .build()
            .map_err(|e| BitError::backend(e.to_string()))?;
        let base = if base_url.trim().is_empty() {
            "http://127.0.0.1:19090".to_string()
        } else {
            base_url.trim_end_matches('/').to_string()
        };
        Ok(Self {
            profile,
            base_url: base,
            auth_token,
            http,
        })
    }

    fn auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if !self.auth_token.is_empty() {
            req.bearer_auth(&self.auth_token)
        } else {
            req
        }
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let resp = self
            .auth(self.http.get(format!("{}{path}", self.base_url)))
            .send()
            .await
            .map_err(|e| BitError::daemon_unreachable(&self.base_url, e))?;
        parse_response(resp).await
    }

    async fn post_json<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T> {
        let resp = self
            .auth(self.http.post(format!("{}{path}", self.base_url)))
            .json(&body)
            .send()
            .await
            .map_err(|e| BitError::daemon_unreachable(&self.base_url, e))?;
        parse_response(resp).await
    }

    async fn action(&self, body: Value) -> Result<()> {
        let _: Value = self.post_json("/api/v1/native/action", body).await?;
        Ok(())
    }
}

async fn parse_response<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| BitError::backend(e.to_string()))?;
    if status.is_client_error() || status.is_server_error() {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes)
            && let (Some(code), Some(msg)) = (
                v.get("code")
                    .and_then(|c| serde_json::from_value(c.clone()).ok()),
                v.get("message").and_then(|m| m.as_str()),
            )
        {
            let mut err = BitError::new(code, msg);
            if let Some(h) = v.get("hint").and_then(|x| x.as_str()) {
                err = err.with_hint(h);
            }
            return Err(err);
        }
        return Err(BitError::backend(format!(
            "bit server HTTP {}: {}",
            status.as_u16(),
            String::from_utf8_lossy(&bytes)
        )));
    }
    serde_json::from_slice(&bytes).map_err(|e| BitError::backend(e.to_string()))
}

#[async_trait]
impl Backend for BitRemoteClient {
    fn name(&self) -> &str {
        &self.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Native
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: false,
            native_streaming: true,
            file_priority: true,
            sequential: true,
            first_last_prio: true,
            force_start: true,
            super_seeding: true,
            categories: true,
            tags: true,
            auto_tmm: true,
            queue_priority: true,
            per_torrent_limits: true,
            share_limits: true,
            global_limits: true,
            alt_speed: true,
            tracker_management: true,
            peers_inspect: true,
            add_peers: true,
            ban_peers: true,
            piece_states: true,
            piece_hashes: true,
            webseeds: true,
            move_location: true,
            rename: true,
            rename_file_folder: true,
            export_torrent: true,
            recheck: true,
            reannounce: true,
            preferences: true,
            logs: true,
            rss: true,
            ..Default::default()
        }
    }

    async fn build_info(&self) -> Result<BuildInfo> {
        self.get_json("/api/v1/native/build-info").await
    }

    async fn list_torrents(&self, filter: &ListFilter) -> Result<Vec<Torrent>> {
        self.post_json(
            "/api/v1/native/torrents/query",
            serde_json::to_value(filter)?,
        )
        .await
    }

    async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}",
            urlencoding::encode(hash)
        ))
        .await
    }

    async fn get_properties(&self, hash: &str) -> Result<TorrentProperties> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/properties",
            urlencoding::encode(hash)
        ))
        .await
    }

    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        let mut body = serde_json::to_value(&opts)?;
        if let Some(raw) = &opts.torrent_bytes {
            body["torrent_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(raw));
        }
        self.post_json("/api/v1/native/torrents", body).await
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        self.action(json!({ "op": "start", "hashes": hashes }))
            .await
    }
    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        self.action(json!({ "op": "stop", "hashes": hashes })).await
    }
    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        self.action(json!({ "op": "remove", "hashes": hashes, "delete_files": delete_files }))
            .await
    }
    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        self.action(json!({ "op": "recheck", "hashes": hashes }))
            .await
    }
    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        self.action(json!({ "op": "reannounce", "hashes": hashes }))
            .await
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/files",
            urlencoding::encode(hash)
        ))
        .await
    }
    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        self.action(json!({ "op": "file_prio", "hash": hash, "file_indices": file_indices, "priority": priority.code() }))
            .await
    }
    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/trackers",
            urlencoding::encode(hash)
        ))
        .await
    }
    async fn add_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.action(json!({ "op": "add_trackers", "hash": hash, "urls": urls }))
            .await
    }
    async fn edit_tracker(&self, hash: &str, orig_url: &str, new_url: &str) -> Result<()> {
        self.action(
            json!({ "op": "edit_tracker", "hash": hash, "orig_url": orig_url, "new_url": new_url }),
        )
        .await
    }
    async fn remove_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.action(json!({ "op": "remove_trackers", "hash": hash, "urls": urls }))
            .await
    }
    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/peers",
            urlencoding::encode(hash)
        ))
        .await
    }
    async fn add_peers(&self, hashes: &[String], peers: &[String]) -> Result<()> {
        self.action(json!({ "op": "add_peers", "hashes": hashes, "peers": peers }))
            .await
    }
    async fn ban_peers(&self, peers: &[String]) -> Result<()> {
        self.action(json!({ "op": "ban_peers", "peers": peers }))
            .await
    }
    async fn get_piece_states(&self, hash: &str) -> Result<Vec<u8>> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/pieces",
            urlencoding::encode(hash)
        ))
        .await
    }
    async fn get_piece_hashes(&self, hash: &str) -> Result<Vec<String>> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/piece-hashes",
            urlencoding::encode(hash)
        ))
        .await
    }
    async fn get_webseeds(&self, hash: &str) -> Result<Vec<WebSeed>> {
        self.get_json(&format!(
            "/api/v1/native/torrents/{}/webseeds",
            urlencoding::encode(hash)
        ))
        .await
    }
    async fn export_torrent(&self, hash: &str) -> Result<Vec<u8>> {
        let resp = self
            .auth(self.http.get(format!(
                "{}/api/v1/native/torrents/{}/export",
                self.base_url,
                urlencoding::encode(hash)
            )))
            .send()
            .await
            .map_err(|e| BitError::daemon_unreachable(&self.base_url, e))?;
        if !resp.status().is_success() {
            return Err(BitError::backend(format!(
                "export failed HTTP {}",
                resp.status().as_u16()
            )));
        }
        Ok(resp.bytes().await.unwrap_or_default().to_vec())
    }
    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        self.action(json!({ "op": "location", "hashes": hashes, "location": location }))
            .await
    }
    async fn set_download_path(&self, hashes: &[String], path: &str) -> Result<()> {
        self.action(json!({ "op": "download_path", "hashes": hashes, "path": path }))
            .await
    }
    async fn rename_torrent(&self, hash: &str, name: &str) -> Result<()> {
        self.action(json!({ "op": "rename", "hash": hash, "name": name }))
            .await
    }
    async fn rename_file(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.action(json!({ "op": "rename_file", "hash": hash, "old_path": old_path, "new_path": new_path }))
            .await
    }
    async fn rename_folder(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.action(json!({ "op": "rename_folder", "hash": hash, "old_path": old_path, "new_path": new_path }))
            .await
    }
    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        self.action(json!({ "op": "queue", "hashes": hashes, "queue": action }))
            .await
    }
    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        self.action(json!({ "op": "limits", "hashes": hashes, "limits": limits }))
            .await
    }
    async fn set_torrent_flags(&self, hashes: &[String], flags: &FlagOptions) -> Result<()> {
        self.action(json!({ "op": "flags", "hashes": hashes, "flags": flags }))
            .await
    }
    async fn list_categories(&self) -> Result<Vec<Category>> {
        self.get_json("/api/v1/native/categories").await
    }
    async fn create_category(&self, name: &str, save_path: &str) -> Result<()> {
        self.action(json!({ "op": "create_category", "name": name, "save_path": save_path }))
            .await
    }
    async fn edit_category(&self, name: &str, save_path: &str) -> Result<()> {
        self.create_category(name, save_path).await
    }
    async fn remove_categories(&self, names: &[String]) -> Result<()> {
        self.action(json!({ "op": "remove_categories", "names": names }))
            .await
    }
    async fn set_category(&self, hashes: &[String], category: &str) -> Result<()> {
        self.action(json!({ "op": "set_category", "hashes": hashes, "category": category }))
            .await
    }
    async fn list_tags(&self) -> Result<Vec<String>> {
        self.get_json("/api/v1/native/tags").await
    }
    async fn create_tags(&self, tags: &[String]) -> Result<()> {
        self.action(json!({ "op": "create_tags", "tags": tags }))
            .await
    }
    async fn delete_tags(&self, tags: &[String]) -> Result<()> {
        self.action(json!({ "op": "delete_tags", "tags": tags }))
            .await
    }
    async fn add_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        self.action(json!({ "op": "add_tags", "hashes": hashes, "tags": tags }))
            .await
    }
    async fn remove_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        self.action(json!({ "op": "remove_tags", "hashes": hashes, "tags": tags }))
            .await
    }
    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        self.get_json("/api/v1/native/stats").await
    }
    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        self.action(json!({ "op": "global_limits", "global_limits": limits }))
            .await
    }
    async fn toggle_alt_speed(&self) -> Result<bool> {
        let v: Value = self
            .post_json("/api/v1/native/alt-speed", json!({}))
            .await?;
        Ok(v.get("alt_speed_enabled")
            .and_then(|b| b.as_bool())
            .unwrap_or(false))
    }
    async fn get_preferences(&self) -> Result<PreferencesMap> {
        self.get_json("/api/v1/native/preferences").await
    }
    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        let _: Value = self
            .post_json("/api/v1/native/preferences", serde_json::to_value(prefs)?)
            .await?;
        Ok(())
    }
    async fn get_logs(&self, limit: usize) -> Result<Vec<LogEntry>> {
        self.get_json(&format!("/api/v1/native/logs?limit={limit}"))
            .await
    }
    async fn get_peer_logs(&self, limit: usize) -> Result<Vec<PeerLogEntry>> {
        self.get_json(&format!("/api/v1/native/peer-logs?limit={limit}"))
            .await
    }
    async fn stream_url(&self, hash: &str, file_index: usize) -> Result<String> {
        Ok(format!(
            "{}/api/v1/stream/{}/{}/{file_index}",
            self.base_url,
            self.profile,
            urlencoding::encode(&hash.to_ascii_lowercase())
        ))
    }
}
