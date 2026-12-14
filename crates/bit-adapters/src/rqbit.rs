use async_trait::async_trait;
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, Capabilities, FilePriority, ListFilter,
    Result, Torrent, TorrentFile, TorrentState, Tracker, TransferStats,
};
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RqbitOptions {
    pub profile: String,
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

pub struct RqbitClient {
    opts: RqbitOptions,
    base_url: String,
    http: reqwest::Client,
}

impl RqbitClient {
    pub fn new(opts: RqbitOptions) -> Result<Self> {
        if opts.base_url.trim().is_empty() {
            return Err(BitError::invalid_input("rqbit url is required"));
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
        let base_url = opts.base_url.trim_end_matches('/').to_string();
        Ok(Self {
            opts,
            base_url,
            http,
        })
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if !self.opts.username.is_empty() {
            req.basic_auth(&self.opts.username, Some(&self.opts.password))
        } else {
            req
        }
    }

    async fn list_entries(&self) -> Result<Vec<RqEntry>> {
        #[derive(Deserialize)]
        struct Wrap {
            #[serde(default)]
            torrents: Vec<RqEntry>,
        }
        let resp = self
            .apply_auth(self.http.get(format!("{}/torrents", self.base_url)))
            .send()
            .await
            .map_err(|e| BitError::backend(format!("rqbit GET /torrents: {e}")))?;
        let wrap: Wrap = resp
            .json()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        Ok(wrap.torrents)
    }

    async fn resolve_id(&self, hash_or_id: &str) -> Result<String> {
        if hash_or_id.parse::<usize>().is_ok() {
            return Ok(hash_or_id.to_string());
        }
        let needle = hash_or_id.to_ascii_lowercase();
        for e in self.list_entries().await? {
            let h = e.info_hash.to_ascii_lowercase();
            if h == needle || h.starts_with(&needle) {
                return Ok(e.id.to_string());
            }
        }
        Err(BitError::not_found("torrent", hash_or_id))
    }
}

#[derive(Deserialize)]
struct RqEntry {
    id: usize,
    info_hash: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    output_folder: String,
}

#[async_trait]
impl Backend for RqbitClient {
    fn name(&self) -> &str {
        &self.opts.profile
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Rqbit
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: false,
            native_streaming: true,
            file_priority: true,
            sequential: true,
            ..Default::default()
        }
    }

    async fn list_torrents(&self, f: &ListFilter) -> Result<Vec<Torrent>> {
        let entries = self.list_entries().await?;
        let mut out = Vec::with_capacity(entries.len());
        for e in entries {
            let stats: serde_json::Value = self
                .apply_auth(
                    self.http
                        .get(format!("{}/torrents/{}/stats/v1", self.base_url, e.id)),
                )
                .send()
                .await
                .ok()
                .map_or(serde_json::Value::Null, |_| serde_json::Value::Null);
            let _ = stats;
            let st_val: serde_json::Value = match self
                .apply_auth(
                    self.http
                        .get(format!("{}/torrents/{}/stats/v1", self.base_url, e.id)),
                )
                .send()
                .await
            {
                Ok(r) => r.json().await.unwrap_or_default(),
                Err(_) => serde_json::Value::Null,
            };

            let total = st_val
                .get("total_bytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let done = st_val
                .get("progress_bytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let up = st_val
                .get("uploaded_bytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let finished = st_val
                .get("finished")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let raw_state = st_val
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("live");
            let state = match raw_state {
                "paused" => TorrentState::Paused,
                "error" => TorrentState::Error,
                "initializing" => TorrentState::Checking,
                _ => {
                    if finished {
                        TorrentState::Seeding
                    } else {
                        TorrentState::Downloading
                    }
                }
            };
            let dl_mbps = st_val
                .pointer("/live/download_speed/mbps")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let up_mbps = st_val
                .pointer("/live/upload_speed/mbps")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);

            let t = Torrent {
                profile: self.opts.profile.clone(),
                backend_kind: BackendKind::Rqbit,
                hash: e.info_hash.to_ascii_lowercase(),
                hash_v2: None,
                name: e.name,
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
                download_speed: (dl_mbps * 1024.0 * 1024.0) as u64,
                upload_speed: (up_mbps * 1024.0 * 1024.0) as u64,
                ratio: if done > 0 {
                    up as f64 / done as f64
                } else {
                    0.0
                },
                eta: -1,
                num_seeds: st_val
                    .pointer("/live/snapshot/peer_stats/live")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0),
                num_leeches: 0,
                total_seeds: 0,
                total_leeches: 0,
                availability: 1.0,
                priority: 0,
                category: String::new(),
                tags: Vec::new(),
                save_path: e.output_folder,
                download_path: String::new(),
                content_path: String::new(),
                tracker: String::new(),
                private: false,
                sequential: true,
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
                error: st_val
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
            };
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
        self.list_torrents(&ListFilter::default())
            .await?
            .into_iter()
            .find(|t| t.hash.eq_ignore_ascii_case(hash))
            .ok_or_else(|| BitError::not_found("torrent", hash))
    }

    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        let mut qs = vec!["overwrite=true".to_string()];
        if opts.paused {
            qs.push("paused=true".into());
        }
        if let Some(sp) = opts.save_path
            && !sp.is_empty()
        {
            qs.push(format!("output_folder={}", urlencoding::encode(&sp)));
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
        let url = format!("{}/torrents?{}", self.base_url, qs.join("&"));
        let req = if let Some(b) = raw_bytes {
            self.apply_auth(self.http.post(url))
                .header("Content-Type", "application/x-bittorrent")
                .body(b)
        } else if let Some(src) = opts.source {
            self.apply_auth(self.http.post(url))
                .header("Content-Type", "text/plain")
                .body(src)
        } else {
            return Err(BitError::invalid_input("source or torrent_bytes required"));
        };
        let resp = req
            .send()
            .await
            .map_err(|e| BitError::backend(format!("rqbit add failed: {e}")))?;
        let val: serde_json::Value = resp.json().await.unwrap_or_default();
        Ok(AddResult {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Rqbit,
            hash: val
                .pointer("/details/info_hash")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase(),
            name: val
                .pointer("/details/name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .into(),
            private: false,
            routed_by: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            let id = self.resolve_id(h).await?;
            self.apply_auth(
                self.http
                    .post(format!("{}/torrents/{id}/start", self.base_url)),
            )
            .send()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        }
        Ok(())
    }

    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        for h in hashes {
            let id = self.resolve_id(h).await?;
            self.apply_auth(
                self.http
                    .post(format!("{}/torrents/{id}/pause", self.base_url)),
            )
            .send()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        }
        Ok(())
    }

    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        let suffix = if delete_files { "delete" } else { "forget" };
        for h in hashes {
            let id = self.resolve_id(h).await?;
            self.apply_auth(
                self.http
                    .post(format!("{}/torrents/{id}/{suffix}", self.base_url)),
            )
            .send()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        }
        Ok(())
    }

    async fn recheck_torrents(&self, _hashes: &[String]) -> Result<()> {
        Err(BitError::unsupported("rqbit", "recheck_torrents"))
    }
    async fn reannounce_torrents(&self, _hashes: &[String]) -> Result<()> {
        Err(BitError::unsupported("rqbit", "reannounce_torrents"))
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        let id = self.resolve_id(hash).await?;
        let val: serde_json::Value = self
            .apply_auth(self.http.get(format!("{}/torrents/{id}", self.base_url)))
            .send()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?
            .json()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?;
        Ok(val
            .get("files")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, f)| TorrentFile {
                index: i,
                path: f
                    .get("name")
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .into(),
                size: f.get("length").and_then(|n| n.as_u64()).unwrap_or(0),
                progress: 0.0,
                priority: if f.get("included").and_then(|b| b.as_bool()).unwrap_or(true) {
                    FilePriority::Normal
                } else {
                    FilePriority::Skip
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
        let id = self.resolve_id(hash).await?;
        let files = self.get_files(hash).await?;
        let included: Vec<usize> = files
            .into_iter()
            .filter_map(|f| {
                let want = if file_indices.contains(&f.index) {
                    priority != FilePriority::Skip
                } else {
                    f.priority != FilePriority::Skip
                };
                if want { Some(f.index) } else { None }
            })
            .collect();
        self.apply_auth(
            self.http
                .post(format!("{}/torrents/{id}/update_only_files", self.base_url)),
        )
        .json(&json!({ "only_files": included }))
        .send()
        .await
        .map_err(|e| BitError::backend(e.to_string()))?;
        Ok(())
    }

    async fn get_trackers(&self, _hash: &str) -> Result<Vec<Tracker>> {
        Ok(Vec::new())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let items = self.list_torrents(&ListFilter::default()).await?;
        Ok(TransferStats {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Rqbit,
            backend_version: "rqbit REST".into(),
            webapi_version: "v1".into(),
            download_speed: items.iter().map(|t| t.download_speed).sum(),
            upload_speed: items.iter().map(|t| t.upload_speed).sum(),
            downloaded_total: items.iter().map(|t| t.downloaded).sum(),
            uploaded_total: items.iter().map(|t| t.uploaded).sum(),
            download_limit: 0,
            upload_limit: 0,
            alt_speed_enabled: false,
            dht_nodes: 0,
            connection_status: "connected".into(),
            free_space_bytes: 0,
            active_torrents: items
                .iter()
                .filter(|t| !matches!(t.state, TorrentState::Paused | TorrentState::Stopped))
                .count(),
            total_torrents: items.len(),
        })
    }

    async fn stream_url(&self, hash: &str, file_index: usize) -> Result<String> {
        let id = self.resolve_id(hash).await?;
        Ok(format!(
            "{}/torrents/{id}/stream/{file_index}",
            self.base_url
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn lists_streams_and_controls_rqbit_rest_api() {
        let app = Router::new()
            .route(
                "/torrents",
                get(|| async {
                    Json(json!({
                        "torrents": [{
                            "id": 7,
                            "info_hash": "9999888877776666555544443333222211110000",
                            "name": "Debian.ISO",
                            "output_folder": "/downloads"
                        }]
                    }))
                })
                .post(|| async {
                    Json(json!({
                        "id": 8,
                        "details": { "info_hash": "0000111122223333444455556666777788889999", "name": "Fedora.ISO" }
                    }))
                }),
            )
            .route(
                "/torrents/7/stats/v1",
                get(|| async {
                    Json(json!({
                        "state": "live",
                        "total_bytes": 1000000,
                        "progress_bytes": 500000,
                        "uploaded_bytes": 100000,
                        "finished": false,
                        "live": {
                            "download_speed": { "mbps": 2.0 },
                            "upload_speed": { "mbps": 0.5 }
                        }
                    }))
                }),
            )
            .route("/torrents/7/pause", post(|| async { Json(json!({})) }))
            .route("/torrents/7/start", post(|| async { Json(json!({})) }));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = RqbitClient::new(RqbitOptions {
            profile: "remote-rqbit".into(),
            base_url: format!("http://{addr}"),
            username: String::new(),
            password: String::new(),
            timeout_sec: 5,
            insecure_tls: false,
        })
        .unwrap();

        let list = client.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Debian.ISO");
        let stream = client.stream_url(&list[0].hash, 0).await.unwrap();
        assert!(stream.ends_with("/torrents/7/stream/0"));
        client.stop_torrents(&[list[0].hash.clone()]).await.unwrap();
        client
            .start_torrents(&[list[0].hash.clone()])
            .await
            .unwrap();
    }
}
