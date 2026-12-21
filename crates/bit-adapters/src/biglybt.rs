use async_trait::async_trait;
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BuildInfo, Capabilities, Category, FilePriority,
    FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter, Peer, PreferencesMap, QueueAction,
    Result, Torrent, TorrentFile, Tracker, TransferStats,
};

use crate::transmission::{TransmissionClient, TransmissionOptions};

#[derive(Debug, Clone)]
pub struct BiglybtOptions {
    pub profile: String,
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

/// BiglyBT adapter speaking BiglyBT's XMWebUI (Transmission RPC compatible protocol + tags/labels).
pub struct BiglybtClient {
    profile: String,
    inner: TransmissionClient,
}

impl BiglybtClient {
    pub fn new(opts: BiglybtOptions) -> Result<Self> {
        let inner = TransmissionClient::new(TransmissionOptions {
            profile: opts.profile.clone(),
            base_url: opts.base_url,
            username: opts.username,
            password: opts.password,
            timeout_sec: opts.timeout_sec,
            insecure_tls: opts.insecure_tls,
        })?;
        Ok(Self {
            profile: opts.profile,
            inner,
        })
    }

    fn tag_kind(mut t: Torrent) -> Torrent {
        t.backend_kind = BackendKind::Biglybt;
        t
    }
}

#[async_trait]
impl Backend for BiglybtClient {
    fn name(&self) -> &str {
        &self.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Biglybt
    }
    fn capabilities(&self) -> Capabilities {
        let mut c = self.inner.capabilities();
        c.pt_whitelisted = false; // conditional per tracker; configurable in profile
        c.piece_states = true;
        c.rename_file_folder = true;
        c
    }

    async fn build_info(&self) -> Result<BuildInfo> {
        let mut bi = self.inner.build_info().await?;
        bi.engine = "biglybt".into();
        Ok(bi)
    }

    async fn list_torrents(&self, filter: &ListFilter) -> Result<Vec<Torrent>> {
        Ok(self
            .inner
            .list_torrents(filter)
            .await?
            .into_iter()
            .map(Self::tag_kind)
            .collect())
    }
    async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
        Ok(Self::tag_kind(self.inner.get_torrent(hash).await?))
    }
    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        let mut r = self.inner.add_torrent(opts).await?;
        r.backend_kind = BackendKind::Biglybt;
        Ok(r)
    }
    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        self.inner.start_torrents(hashes).await
    }
    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        self.inner.stop_torrents(hashes).await
    }
    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        self.inner.remove_torrents(hashes, delete_files).await
    }
    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        self.inner.recheck_torrents(hashes).await
    }
    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        self.inner.reannounce_torrents(hashes).await
    }
    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        self.inner.get_files(hash).await
    }
    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        self.inner
            .set_file_priority(hash, file_indices, priority)
            .await
    }
    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        self.inner.get_trackers(hash).await
    }
    async fn add_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.inner.add_trackers(hash, urls).await
    }
    async fn edit_tracker(&self, hash: &str, orig_url: &str, new_url: &str) -> Result<()> {
        self.inner.edit_tracker(hash, orig_url, new_url).await
    }
    async fn remove_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.inner.remove_trackers(hash, urls).await
    }
    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        self.inner.get_peers(hash).await
    }
    async fn get_piece_states(&self, hash: &str) -> Result<Vec<u8>> {
        self.inner.get_piece_states(hash).await
    }
    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        self.inner.set_location(hashes, location).await
    }
    async fn rename_torrent(&self, hash: &str, name: &str) -> Result<()> {
        self.inner.rename_torrent(hash, name).await
    }
    async fn rename_file(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.inner.rename_file(hash, old_path, new_path).await
    }
    async fn rename_folder(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.inner.rename_folder(hash, old_path, new_path).await
    }
    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        self.inner.set_queue_priority(hashes, action).await
    }
    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        self.inner.set_torrent_limits(hashes, limits).await
    }
    async fn set_torrent_flags(&self, hashes: &[String], flags: &FlagOptions) -> Result<()> {
        self.inner.set_torrent_flags(hashes, flags).await
    }
    async fn list_categories(&self) -> Result<Vec<Category>> {
        let tags = self.list_tags().await?;
        Ok(tags
            .into_iter()
            .map(|name| Category {
                name,
                save_path: String::new(),
                download_path: String::new(),
            })
            .collect())
    }
    async fn list_tags(&self) -> Result<Vec<String>> {
        self.inner.list_tags().await
    }
    async fn add_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        self.inner.add_tags(hashes, tags).await
    }
    async fn remove_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        self.inner.remove_tags(hashes, tags).await
    }
    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let mut st = self.inner.get_transfer_stats().await?;
        st.backend_kind = BackendKind::Biglybt;
        if !st.backend_version.to_ascii_lowercase().contains("biglybt") {
            st.backend_version = format!("BiglyBT (XMWebUI {})", st.backend_version);
        }
        Ok(st)
    }
    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        self.inner.set_global_limits(limits).await
    }
    async fn toggle_alt_speed(&self) -> Result<bool> {
        self.inner.toggle_alt_speed().await
    }
    async fn get_preferences(&self) -> Result<PreferencesMap> {
        self.inner.get_preferences().await
    }
    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        self.inner.set_preferences(prefs).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn speaks_biglybt_xmwebui_rpc_protocol() {
        let app = Router::new().route(
            "/transmission/rpc",
            post(|headers: HeaderMap, Json(req): Json<Value>| async move {
                if headers.get("X-Transmission-Session-Id").is_none() {
                    return (
                        StatusCode::CONFLICT,
                        [("X-Transmission-Session-Id", "bigly-sid-1")],
                        "need sid",
                    )
                        .into_response();
                }
                let method = req["method"].as_str().unwrap_or("");
                let args = match method {
                    "session-get" => json!({ "version": "BiglyBT 3.6.0.0", "rpc-version": 17 }),
                    "session-stats" => json!({ "downloadSpeed": 12000, "uploadSpeed": 34000, "activeTorrentCount": 1, "torrentCount": 1 }),
                    "torrent-get" => json!({
                        "torrents": [{
                            "id": 1,
                            "hashString": "fedcba9876543210fedcba9876543210fedcba98",
                            "name": "BiglyBT.Swarm.Archive",
                            "status": 6,
                            "percentDone": 1.0,
                            "totalSize": 100000,
                            "labels": ["swarm-merge", "archive"],
                            "isPrivate": false,
                            "pieces": "/w==",
                            "pieceCount": 8
                        }]
                    }),
                    _ => json!({}),
                };
                Json(json!({ "result": "success", "arguments": args })).into_response()
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = BiglybtClient::new(BiglybtOptions {
            profile: "bigly".into(),
            base_url: format!("http://{addr}/transmission/rpc"),
            username: String::new(),
            password: String::new(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();

        let items = client.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].backend_kind, BackendKind::Biglybt);
        assert_eq!(items[0].tags, vec!["swarm-merge", "archive"]);
        let pieces = client.get_piece_states(&items[0].hash).await.unwrap();
        assert_eq!(pieces, vec![2; 8]);
        let stats = client.get_transfer_stats().await.unwrap();
        assert!(stats.backend_version.contains("BiglyBT"));
    }
}
