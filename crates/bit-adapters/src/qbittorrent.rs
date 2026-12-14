use async_trait::async_trait;
use bit_core::redact::{redact_string, redact_torrent, redact_url};
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, BuildInfo, Capabilities, Category,
    FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter, LogEntry, Peer,
    PeerLogEntry, PreferencesMap, QueueAction, Result, RssFeed, RssRule, SearchPlugin,
    SearchResult, Torrent, TorrentFile, TorrentProperties, TorrentState, Tracker, TransferStats,
    WebSeed,
};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct QbOptions {
    pub profile: String,
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub bearer_token: String,
    pub timeout_sec: u64,
    pub insecure_tls: bool,
}

#[derive(Debug, Default)]
struct SessionState {
    logged_in: bool,
    app_version: String,
    webapi_version: String,
    use_v5_stop_api: bool,
}

/// Complete 1:1 qBittorrent WebUI API v2 adapter supporting v4.x (`pause/resume`) and v5.0+ (`stop/start` + Bearer token).
pub struct QbittorrentClient {
    opts: QbOptions,
    base_url: String,
    http: reqwest::Client,
    state: Arc<Mutex<SessionState>>,
}

impl QbittorrentClient {
    pub fn new(opts: QbOptions) -> Result<Self> {
        if opts.base_url.trim().is_empty() {
            return Err(BitError::invalid_input("qbittorrent url is required"));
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
        let base_url = opts.base_url.trim_end_matches('/').to_string();
        Ok(Self {
            opts,
            base_url,
            http,
            state: Arc::new(Mutex::new(SessionState::default())),
        })
    }

    async fn ensure_auth(&self) -> Result<()> {
        let mut st = self.state.lock().await;
        if st.logged_in {
            return Ok(());
        }
        if self.opts.bearer_token.is_empty() && !self.opts.username.is_empty() {
            let resp = self
                .http
                .post(format!("{}/api/v2/auth/login", self.base_url))
                .header("Referer", &self.base_url)
                .form(&[
                    ("username", self.opts.username.as_str()),
                    ("password", self.opts.password.as_str()),
                ])
                .send()
                .await
                .map_err(|e| BitError::backend(format!("qBittorrent login failed: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() || text.trim() != "Ok." {
                return Err(BitError::auth_failed(format!(
                    "qBittorrent login failed (HTTP {}): {}",
                    status.as_u16(),
                    text.trim()
                )));
            }
        }
        st.logged_in = true;

        // Detect app version and WebAPI version to select v5 stop/start vs v4 pause/resume.
        if let Ok(v) = self.raw_get_text("/api/v2/app/version").await {
            st.app_version = v.trim().to_string();
        }
        if let Ok(wv) = self.raw_get_text("/api/v2/app/webapiVersion").await {
            st.webapi_version = wv.trim().to_string();
            st.use_v5_stop_api = is_at_least_version(&st.webapi_version, 2, 11, 0);
        }
        Ok(())
    }

    async fn raw_get_text(&self, path: &str) -> Result<String> {
        let bytes = self.raw_get_bytes(path).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn raw_get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let mut req = self
            .http
            .get(format!("{}{path}", self.base_url))
            .header("Referer", &self.base_url);
        if !self.opts.bearer_token.is_empty() {
            req = req.bearer_auth(&self.opts.bearer_token);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| BitError::backend(format!("qBittorrent GET {path}: {e}")))?;
        let status = resp.status();
        let data = resp
            .bytes()
            .await
            .map_err(|e| BitError::backend(e.to_string()))?
            .to_vec();
        check_status("GET", path, status, &data)?;
        Ok(data)
    }

    async fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        self.ensure_auth().await?;
        match self.raw_get_bytes(path).await {
            Err(e)
                if e.code == bit_core::ErrorCode::AuthFailed
                    && self.opts.bearer_token.is_empty() =>
            {
                self.state.lock().await.logged_in = false;
                self.ensure_auth().await?;
                self.raw_get_bytes(path).await
            }
            other => other,
        }
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        let bytes = self.get_bytes(path).await?;
        serde_json::from_slice(&bytes)
            .map_err(|e| BitError::backend(format!("decode qBittorrent {path}: {e}")))
    }

    async fn post_form(&self, path: &str, params: &[(&str, String)]) -> Result<String> {
        self.ensure_auth().await?;
        for attempt in 0..2 {
            let mut req = self
                .http
                .post(format!("{}{path}", self.base_url))
                .header("Referer", &self.base_url)
                .form(params);
            if !self.opts.bearer_token.is_empty() {
                req = req.bearer_auth(&self.opts.bearer_token);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| BitError::backend(format!("qBittorrent POST {path}: {e}")))?;
            let status = resp.status();
            let data = resp
                .bytes()
                .await
                .map_err(|e| BitError::backend(e.to_string()))?;
            match check_status("POST", path, status, &data) {
                Ok(()) => return Ok(String::from_utf8_lossy(&data).into_owned()),
                Err(e)
                    if attempt == 0
                        && e.code == bit_core::ErrorCode::AuthFailed
                        && self.opts.bearer_token.is_empty() =>
                {
                    self.state.lock().await.logged_in = false;
                    self.ensure_auth().await?;
                }
                Err(e) => return Err(e),
            }
        }
        Err(BitError::auth_failed(
            "qBittorrent authentication retry failed",
        ))
    }
}

fn check_status(method: &str, path: &str, status: reqwest::StatusCode, body: &[u8]) -> Result<()> {
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(BitError::auth_failed(
            "qBittorrent unauthorized or session expired",
        ));
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(BitError::not_found("qbittorrent resource", path));
    }
    if status.is_client_error() || status.is_server_error() {
        return Err(BitError::backend(format!(
            "qBittorrent {method} {path} failed (HTTP {}): {}",
            status.as_u16(),
            String::from_utf8_lossy(body).trim()
        )));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct QbTorrent {
    hash: String,
    #[serde(default)]
    infohash_v2: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    total_size: u64,
    #[serde(default)]
    downloaded: u64,
    #[serde(default)]
    uploaded: u64,
    #[serde(default)]
    downloaded_session: u64,
    #[serde(default)]
    uploaded_session: u64,
    #[serde(default)]
    amount_left: u64,
    #[serde(default)]
    dlspeed: u64,
    #[serde(default)]
    upspeed: u64,
    #[serde(default)]
    ratio: f64,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    num_seeds: i64,
    #[serde(default)]
    num_leechs: i64,
    #[serde(default)]
    num_complete: i64,
    #[serde(default)]
    num_incomplete: i64,
    #[serde(default)]
    availability: f64,
    #[serde(default)]
    priority: i64,
    #[serde(default)]
    category: String,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    save_path: String,
    #[serde(default)]
    download_path: String,
    #[serde(default)]
    content_path: String,
    #[serde(default)]
    tracker: String,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    seq_dl: bool,
    #[serde(default)]
    f_l_piece_prio: bool,
    #[serde(default)]
    force_start: bool,
    #[serde(default)]
    super_seeding: bool,
    #[serde(default)]
    auto_tmm: bool,
    #[serde(default)]
    dl_limit: i64,
    #[serde(default)]
    up_limit: i64,
    #[serde(default)]
    ratio_limit: f64,
    #[serde(default)]
    seeding_time_limit: i64,
    #[serde(default)]
    inactive_seeding_time_limit: i64,
    #[serde(default)]
    seeding_time: i64,
    #[serde(default)]
    time_active: i64,
    #[serde(default)]
    added_on: i64,
    #[serde(default)]
    completion_on: i64,
    #[serde(default)]
    last_activity: i64,
    #[serde(default)]
    magnet_uri: String,
    #[serde(default)]
    comment: String,
}

#[async_trait]
impl Backend for QbittorrentClient {
    fn name(&self) -> &str {
        &self.opts.profile
    }

    fn kind(&self) -> BackendKind {
        BackendKind::Qbittorrent
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            pt_whitelisted: true,
            native_streaming: false,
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
            search_plugins: true,
        }
    }

    async fn build_info(&self) -> Result<BuildInfo> {
        self.ensure_auth().await?;
        let st = self.state.lock().await.clone_summary();
        let bi: serde_json::Value = self
            .get_json("/api/v2/app/buildInfo")
            .await
            .unwrap_or_default();
        Ok(BuildInfo {
            version: st.0,
            webapi_version: st.1,
            libtorrent: bi
                .get("libtorrent")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            engine: "qbittorrent".into(),
            bitness: bi.get("bitness").and_then(|v| v.as_u64()).unwrap_or(64) as u32,
        })
    }

    async fn list_torrents(&self, f: &ListFilter) -> Result<Vec<Torrent>> {
        let mut qs = Vec::new();
        if let Some(st) = &f.state
            && !st.is_empty()
            && !st.eq_ignore_ascii_case("all")
        {
            qs.push(format!(
                "filter={}",
                urlencoding::encode(&map_qb_filter(st))
            ));
        }
        if let Some(cat) = &f.category
            && !cat.is_empty()
        {
            qs.push(format!("category={}", urlencoding::encode(cat)));
        }
        if let Some(tag) = &f.tag
            && !tag.is_empty()
        {
            qs.push(format!("tag={}", urlencoding::encode(tag)));
        }
        if !f.hashes.is_empty() {
            qs.push(format!(
                "hashes={}",
                urlencoding::encode(&f.hashes.join("|"))
            ));
        }
        if let Some(sort) = &f.sort
            && !sort.is_empty()
        {
            qs.push(format!("sort={}", urlencoding::encode(&map_qb_sort(sort))));
        }
        if f.reverse {
            qs.push("reverse=true".to_string());
        }
        if f.query.as_deref().unwrap_or("").is_empty() {
            if let Some(lim) = f.limit
                && lim > 0
            {
                qs.push(format!("limit={lim}"));
            }
            if let Some(off) = f.offset
                && off > 0
            {
                qs.push(format!("offset={off}"));
            }
        }

        let path = if qs.is_empty() {
            "/api/v2/torrents/info".to_string()
        } else {
            format!("/api/v2/torrents/info?{}", qs.join("&"))
        };

        let items: Vec<QbTorrent> = self.get_json(&path).await?;
        let query_lower = f.query.as_deref().unwrap_or("").to_ascii_lowercase();
        let mut out: Vec<Torrent> = items
            .into_iter()
            .map(|it| convert_qb_torrent(&self.opts.profile, it))
            .filter(|t| {
                query_lower.is_empty() || t.name.to_ascii_lowercase().contains(&query_lower)
            })
            .collect();

        if !query_lower.is_empty() {
            let off = f.offset.unwrap_or(0);
            if off >= out.len() {
                return Ok(Vec::new());
            }
            if off > 0 {
                out = out.split_off(off);
            }
            if let Some(lim) = f.limit
                && lim > 0
                && out.len() > lim
            {
                out.truncate(lim);
            }
        }
        Ok(out)
    }

    async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
        let mut items = self
            .list_torrents(&ListFilter {
                hashes: vec![hash.to_string()],
                ..Default::default()
            })
            .await?;
        let mut t = items
            .pop()
            .ok_or_else(|| BitError::not_found("torrent", hash))?;
        if let Ok(props) = self.get_properties(&t.hash).await {
            if props.is_private {
                t.private = true;
            }
            if !props.comment.is_empty() {
                t.comment = props.comment;
            }
            if props.seeding_time > 0 {
                t.seeding_time = props.seeding_time;
            }
        }
        Ok(t)
    }

    async fn get_properties(&self, hash: &str) -> Result<TorrentProperties> {
        #[derive(Deserialize)]
        struct QbProps {
            #[serde(default)]
            save_path: String,
            #[serde(default)]
            creation_date: i64,
            #[serde(default)]
            piece_size: u64,
            #[serde(default)]
            pieces_have: u64,
            #[serde(default)]
            pieces_num: u64,
            #[serde(default)]
            comment: String,
            #[serde(default)]
            created_by: String,
            #[serde(default)]
            total_wasted: u64,
            #[serde(default)]
            total_uploaded: u64,
            #[serde(default)]
            total_downloaded: u64,
            #[serde(default)]
            up_limit: i64,
            #[serde(default)]
            dl_limit: i64,
            #[serde(default)]
            time_elapsed: i64,
            #[serde(default)]
            seeding_time: i64,
            #[serde(default)]
            nb_connections: i64,
            #[serde(default)]
            nb_connections_limit: i64,
            #[serde(default)]
            share_ratio: f64,
            #[serde(default)]
            addition_date: i64,
            #[serde(default)]
            completion_date: i64,
            #[serde(default)]
            is_private: bool,
            #[serde(default)]
            reannounce: i64,
        }
        let p: QbProps = self
            .get_json(&format!(
                "/api/v2/torrents/properties?hash={}",
                urlencoding::encode(hash)
            ))
            .await?;
        Ok(TorrentProperties {
            hash: hash.to_ascii_lowercase(),
            save_path: p.save_path,
            creation_date: p.creation_date,
            piece_size: p.piece_size,
            pieces_have: p.pieces_have,
            pieces_num: p.pieces_num,
            comment: p.comment,
            created_by: p.created_by,
            total_wasted: p.total_wasted,
            total_uploaded: p.total_uploaded,
            total_downloaded: p.total_downloaded,
            up_limit: p.up_limit,
            dl_limit: p.dl_limit,
            time_elapsed: p.time_elapsed,
            seeding_time: p.seeding_time,
            nb_connections: p.nb_connections,
            nb_connections_limit: p.nb_connections_limit,
            share_ratio: p.share_ratio,
            addition_date: p.addition_date,
            completion_date: p.completion_date,
            is_private: p.is_private,
            reannounce: p.reannounce,
        })
    }

    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        self.ensure_auth().await?;
        let mut form = Form::new();

        let mut raw_bytes = opts.torrent_bytes.clone();
        let mut filename = opts
            .filename
            .clone()
            .unwrap_or_else(|| "upload.torrent".into());
        if raw_bytes.is_none()
            && let Some(src) = &opts.source
        {
            let lower = src.trim().to_ascii_lowercase();
            if !lower.starts_with("magnet:?")
                && !lower.starts_with("http://")
                && !lower.starts_with("https://")
                && Path::new(src.trim()).exists()
            {
                raw_bytes = Some(std::fs::read(src.trim())?);
                if let Some(f) = Path::new(src.trim()).file_name() {
                    filename = f.to_string_lossy().into_owned();
                }
            }
        }

        if let Some(bytes) = raw_bytes {
            let part = Part::bytes(bytes)
                .file_name(filename)
                .mime_str("application/x-bittorrent")
                .map_err(|e| BitError::backend(e.to_string()))?;
            form = form.part("torrents", part);
        } else if let Some(src) = &opts.source {
            form = form.text("urls", src.clone());
        } else {
            return Err(BitError::invalid_input("source or torrent_bytes required"));
        }

        if let Some(sp) = opts.save_path
            && !sp.is_empty()
        {
            form = form.text("savepath", sp);
        }
        if let Some(dp) = opts.download_path
            && !dp.is_empty()
        {
            form = form.text("downloadPath", dp);
        }
        if let Some(cat) = opts.category
            && !cat.is_empty()
        {
            form = form.text("category", cat);
        }
        if !opts.tags.is_empty() {
            form = form.text("tags", opts.tags.join(","));
        }
        if opts.paused {
            form = form.text("stopped", "true").text("paused", "true");
        }
        if opts.sequential {
            form = form.text("sequentialDownload", "true");
        }
        if opts.first_last_piece_prio {
            form = form.text("firstLastPiecePrio", "true");
        }
        if opts.skip_checking {
            form = form.text("skip_checking", "true");
        }
        if let Some(tmm) = opts.auto_tmm {
            form = form.text("autoTMM", tmm.to_string());
        }
        if let Some(layout) = opts.content_layout
            && !layout.is_empty()
        {
            form = form.text("contentLayout", layout);
        }
        if let Some(dl) = opts.download_limit
            && dl > 0
        {
            form = form.text("dlLimit", dl.to_string());
        }
        if let Some(up) = opts.upload_limit
            && up > 0
        {
            form = form.text("upLimit", up.to_string());
        }
        if let Some(ratio) = opts.ratio_limit
            && ratio > 0.0
        {
            form = form.text("ratioLimit", format!("{ratio:.3}"));
        }
        if let Some(st) = opts.seeding_time_limit
            && st > 0
        {
            form = form.text("seedingTimeLimit", st.to_string());
        }
        if let Some(rename) = &opts.rename
            && !rename.is_empty()
        {
            form = form.text("rename", rename.clone());
        }
        if let Some(cookie) = opts.cookie
            && !cookie.is_empty()
        {
            form = form.text("cookie", cookie);
        }

        let mut req = self
            .http
            .post(format!("{}/api/v2/torrents/add", self.base_url))
            .header("Referer", &self.base_url)
            .multipart(form);
        if !self.opts.bearer_token.is_empty() {
            req = req.bearer_auth(&self.opts.bearer_token);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| BitError::backend(format!("qBittorrent add failed: {e}")))?;
        let status = resp.status();
        let body = resp.bytes().await.unwrap_or_default();
        check_status("POST", "/api/v2/torrents/add", status, &body)?;
        if String::from_utf8_lossy(&body)
            .to_ascii_lowercase()
            .contains("fails")
        {
            return Err(BitError::backend("qBittorrent rejected torrent add"));
        }

        Ok(AddResult {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Qbittorrent,
            hash: String::new(),
            name: opts.rename.unwrap_or_default(),
            private: false,
            routed_by: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        self.ensure_auth().await?;
        let path = if self.state.lock().await.use_v5_stop_api {
            "/api/v2/torrents/start"
        } else {
            "/api/v2/torrents/resume"
        };
        self.post_form(path, &[("hashes", hashes.join("|"))])
            .await?;
        Ok(())
    }

    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        self.ensure_auth().await?;
        let path = if self.state.lock().await.use_v5_stop_api {
            "/api/v2/torrents/stop"
        } else {
            "/api/v2/torrents/pause"
        };
        self.post_form(path, &[("hashes", hashes.join("|"))])
            .await?;
        Ok(())
    }

    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/delete",
            &[
                ("hashes", hashes.join("|")),
                ("deleteFiles", delete_files.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        self.post_form("/api/v2/torrents/recheck", &[("hashes", hashes.join("|"))])
            .await?;
        Ok(())
    }

    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/reannounce",
            &[("hashes", hashes.join("|"))],
        )
        .await?;
        Ok(())
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        #[derive(Deserialize)]
        struct QbFile {
            #[serde(default)]
            index: Option<usize>,
            name: String,
            size: u64,
            progress: f64,
            priority: i64,
            #[serde(default)]
            availability: f64,
            #[serde(default)]
            is_seed: bool,
        }
        let items: Vec<QbFile> = self
            .get_json(&format!(
                "/api/v2/torrents/files?hash={}",
                urlencoding::encode(hash)
            ))
            .await?;
        Ok(items
            .into_iter()
            .enumerate()
            .map(|(i, f)| TorrentFile {
                index: f.index.unwrap_or(i),
                path: f.name,
                size: f.size,
                progress: f.progress,
                priority: FilePriority::from_code(f.priority),
                availability: f.availability,
                is_seed: f.is_seed,
            })
            .collect())
    }

    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        let ids: Vec<String> = file_indices.iter().map(|i| i.to_string()).collect();
        self.post_form(
            "/api/v2/torrents/filePrio",
            &[
                ("hash", hash.to_string()),
                ("id", ids.join("|")),
                ("priority", priority.code().to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        #[derive(Deserialize)]
        struct QbTracker {
            url: String,
            status: i32,
            tier: i32,
            #[serde(default)]
            num_peers: i64,
            #[serde(default)]
            num_seeds: i64,
            #[serde(default)]
            num_leeches: i64,
            #[serde(default)]
            num_downloaded: i64,
            #[serde(default)]
            msg: String,
        }
        let items: Vec<QbTracker> = self
            .get_json(&format!(
                "/api/v2/torrents/trackers?hash={}",
                urlencoding::encode(hash)
            ))
            .await?;
        Ok(items
            .into_iter()
            .map(|tr| Tracker {
                url: redact_url(&tr.url),
                status: match tr.status {
                    0 => "disabled",
                    1 => "not_contacted",
                    2 => "working",
                    3 => "updating",
                    4 => "error",
                    _ => "unknown",
                }
                .to_string(),
                tier: tr.tier,
                num_peers: tr.num_peers,
                num_seeds: tr.num_seeds,
                num_leeches: tr.num_leeches,
                num_downloaded: tr.num_downloaded,
                message: redact_string(&tr.msg),
            })
            .collect())
    }

    async fn add_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/addTrackers",
            &[("hash", hash.to_string()), ("urls", urls.join("\n"))],
        )
        .await?;
        Ok(())
    }

    async fn edit_tracker(&self, hash: &str, orig_url: &str, new_url: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/editTracker",
            &[
                ("hash", hash.to_string()),
                ("origUrl", orig_url.to_string()),
                ("newUrl", new_url.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn remove_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/removeTrackers",
            &[("hash", hash.to_string()), ("urls", urls.join("|"))],
        )
        .await?;
        Ok(())
    }

    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            peers: HashMap<String, QbPeer>,
        }
        #[derive(Deserialize)]
        struct QbPeer {
            #[serde(default)]
            ip: String,
            #[serde(default)]
            port: u16,
            #[serde(default)]
            client: String,
            #[serde(default)]
            country: String,
            #[serde(default)]
            progress: f64,
            #[serde(default)]
            dl_speed: u64,
            #[serde(default)]
            up_speed: u64,
            #[serde(default)]
            downloaded: u64,
            #[serde(default)]
            uploaded: u64,
            #[serde(default)]
            flags: String,
            #[serde(default)]
            connection: String,
            #[serde(default)]
            relevance: f64,
        }
        let resp: Resp = self
            .get_json(&format!(
                "/api/v2/sync/torrentPeers?hash={}",
                urlencoding::encode(hash)
            ))
            .await?;
        Ok(resp
            .peers
            .into_iter()
            .map(|(addr, p)| Peer {
                address: if p.ip.is_empty() { addr } else { p.ip },
                port: p.port,
                client: p.client,
                country: p.country,
                progress: p.progress,
                download_speed: p.dl_speed,
                upload_speed: p.up_speed,
                downloaded: p.downloaded,
                uploaded: p.uploaded,
                flags: p.flags,
                connection: p.connection,
                relevance: p.relevance,
            })
            .collect())
    }

    async fn add_peers(&self, hashes: &[String], peers: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/addPeers",
            &[("hashes", hashes.join("|")), ("peers", peers.join("|"))],
        )
        .await?;
        Ok(())
    }

    async fn ban_peers(&self, peers: &[String]) -> Result<()> {
        self.post_form("/api/v2/transfer/banPeers", &[("peers", peers.join("|"))])
            .await?;
        Ok(())
    }

    async fn get_piece_states(&self, hash: &str) -> Result<Vec<u8>> {
        self.get_json(&format!(
            "/api/v2/torrents/pieceStates?hash={}",
            urlencoding::encode(hash)
        ))
        .await
    }

    async fn get_piece_hashes(&self, hash: &str) -> Result<Vec<String>> {
        self.get_json(&format!(
            "/api/v2/torrents/pieceHashes?hash={}",
            urlencoding::encode(hash)
        ))
        .await
    }

    async fn get_webseeds(&self, hash: &str) -> Result<Vec<WebSeed>> {
        self.get_json(&format!(
            "/api/v2/torrents/webseeds?hash={}",
            urlencoding::encode(hash)
        ))
        .await
    }

    async fn export_torrent(&self, hash: &str) -> Result<Vec<u8>> {
        self.get_bytes(&format!(
            "/api/v2/torrents/export?hash={}",
            urlencoding::encode(hash)
        ))
        .await
    }

    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/setLocation",
            &[
                ("hashes", hashes.join("|")),
                ("location", location.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn set_download_path(&self, hashes: &[String], path: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/setDownloadPath",
            &[("id", hashes.join("|")), ("path", path.to_string())],
        )
        .await?;
        Ok(())
    }

    async fn rename_torrent(&self, hash: &str, name: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/rename",
            &[("hash", hash.to_string()), ("name", name.to_string())],
        )
        .await?;
        Ok(())
    }

    async fn rename_file(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/renameFile",
            &[
                ("hash", hash.to_string()),
                ("oldPath", old_path.to_string()),
                ("newPath", new_path.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn rename_folder(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/renameFolder",
            &[
                ("hash", hash.to_string()),
                ("oldPath", old_path.to_string()),
                ("newPath", new_path.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        let path = match action {
            QueueAction::Top => "/api/v2/torrents/topPrio",
            QueueAction::Up => "/api/v2/torrents/increasePrio",
            QueueAction::Down => "/api/v2/torrents/decreasePrio",
            QueueAction::Bottom => "/api/v2/torrents/bottomPrio",
        };
        self.post_form(path, &[("hashes", hashes.join("|"))])
            .await?;
        Ok(())
    }

    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        let h = hashes.join("|");
        if let Some(dl) = limits.download_limit {
            self.post_form(
                "/api/v2/torrents/setDownloadLimit",
                &[("hashes", h.clone()), ("limit", dl.to_string())],
            )
            .await?;
        }
        if let Some(up) = limits.upload_limit {
            self.post_form(
                "/api/v2/torrents/setUploadLimit",
                &[("hashes", h.clone()), ("limit", up.to_string())],
            )
            .await?;
        }
        if limits.ratio_limit.is_some()
            || limits.seeding_time_limit.is_some()
            || limits.inactive_seeding_time_limit.is_some()
        {
            self.post_form(
                "/api/v2/torrents/setShareLimits",
                &[
                    ("hashes", h),
                    (
                        "ratioLimit",
                        limits
                            .ratio_limit
                            .map(|v| format!("{v:.3}"))
                            .unwrap_or_else(|| "-2".into()),
                    ),
                    (
                        "seedingTimeLimit",
                        limits
                            .seeding_time_limit
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "-2".into()),
                    ),
                    (
                        "inactiveSeedingTimeLimit",
                        limits
                            .inactive_seeding_time_limit
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "-2".into()),
                    ),
                ],
            )
            .await?;
        }
        Ok(())
    }

    async fn set_torrent_flags(&self, hashes: &[String], flags: &FlagOptions) -> Result<()> {
        let h = hashes.join("|");
        // Sequential and first/last endpoints toggle in qBittorrent; check current value first for idempotency.
        if flags.sequential.is_some() || flags.first_last_prio.is_some() {
            let items = self
                .list_torrents(&ListFilter {
                    hashes: hashes.to_vec(),
                    ..Default::default()
                })
                .await?;
            let mut to_seq = Vec::new();
            let mut to_fl = Vec::new();
            for it in items {
                if let Some(want) = flags.sequential
                    && it.sequential != want
                {
                    to_seq.push(it.hash.clone());
                }
                if let Some(want) = flags.first_last_prio
                    && it.first_last_prio != want
                {
                    to_fl.push(it.hash.clone());
                }
            }
            if !to_seq.is_empty() {
                self.post_form(
                    "/api/v2/torrents/toggleSequentialDownload",
                    &[("hashes", to_seq.join("|"))],
                )
                .await?;
            }
            if !to_fl.is_empty() {
                self.post_form(
                    "/api/v2/torrents/toggleFirstLastPiecePrio",
                    &[("hashes", to_fl.join("|"))],
                )
                .await?;
            }
        }
        if let Some(v) = flags.force_start {
            self.post_form(
                "/api/v2/torrents/setForceStart",
                &[("hashes", h.clone()), ("value", v.to_string())],
            )
            .await?;
        }
        if let Some(v) = flags.super_seeding {
            self.post_form(
                "/api/v2/torrents/setSuperSeeding",
                &[("hashes", h.clone()), ("value", v.to_string())],
            )
            .await?;
        }
        if let Some(v) = flags.auto_tmm {
            self.post_form(
                "/api/v2/torrents/setAutoManagement",
                &[("hashes", h), ("enable", v.to_string())],
            )
            .await?;
        }
        Ok(())
    }

    async fn list_categories(&self) -> Result<Vec<Category>> {
        #[derive(Deserialize)]
        struct QbCat {
            #[serde(default)]
            name: String,
            #[serde(default, rename = "savePath")]
            save_path: String,
            #[serde(default, rename = "download_path")]
            download_path: String,
        }
        let m: HashMap<String, QbCat> = self.get_json("/api/v2/torrents/categories").await?;
        let mut out: Vec<Category> = m
            .into_iter()
            .map(|(k, v)| Category {
                name: if v.name.is_empty() { k } else { v.name },
                save_path: v.save_path,
                download_path: v.download_path,
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    async fn create_category(&self, name: &str, save_path: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/createCategory",
            &[
                ("category", name.to_string()),
                ("savePath", save_path.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn edit_category(&self, name: &str, save_path: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/editCategory",
            &[
                ("category", name.to_string()),
                ("savePath", save_path.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn remove_categories(&self, names: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/removeCategories",
            &[("categories", names.join("\n"))],
        )
        .await?;
        Ok(())
    }

    async fn set_category(&self, hashes: &[String], category: &str) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/setCategory",
            &[
                ("hashes", hashes.join("|")),
                ("category", category.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn list_tags(&self) -> Result<Vec<String>> {
        self.get_json("/api/v2/torrents/tags").await
    }

    async fn create_tags(&self, tags: &[String]) -> Result<()> {
        self.post_form("/api/v2/torrents/createTags", &[("tags", tags.join(","))])
            .await?;
        Ok(())
    }

    async fn delete_tags(&self, tags: &[String]) -> Result<()> {
        self.post_form("/api/v2/torrents/deleteTags", &[("tags", tags.join(","))])
            .await?;
        Ok(())
    }

    async fn add_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/addTags",
            &[("hashes", hashes.join("|")), ("tags", tags.join(","))],
        )
        .await?;
        Ok(())
    }

    async fn remove_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/torrents/removeTags",
            &[("hashes", hashes.join("|")), ("tags", tags.join(","))],
        )
        .await?;
        Ok(())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        #[derive(Deserialize)]
        struct QbInfo {
            #[serde(default)]
            dl_info_speed: u64,
            #[serde(default)]
            up_info_speed: u64,
            #[serde(default)]
            dl_info_data: u64,
            #[serde(default)]
            up_info_data: u64,
            #[serde(default)]
            dl_rate_limit: i64,
            #[serde(default)]
            up_rate_limit: i64,
            #[serde(default)]
            dht_nodes: u64,
            #[serde(default)]
            connection_status: String,
        }
        let info: QbInfo = self.get_json("/api/v2/transfer/info").await?;
        let alt = self
            .get_bytes("/api/v2/transfer/speedLimitsMode")
            .await
            .map(|b| String::from_utf8_lossy(&b).trim() == "1")
            .unwrap_or(false);
        let (app_ver, webapi_ver) = self.state.lock().await.clone_summary();
        Ok(TransferStats {
            profile: self.opts.profile.clone(),
            backend_kind: BackendKind::Qbittorrent,
            backend_version: app_ver,
            webapi_version: webapi_ver,
            download_speed: info.dl_info_speed,
            upload_speed: info.up_info_speed,
            downloaded_total: info.dl_info_data,
            uploaded_total: info.up_info_data,
            download_limit: info.dl_rate_limit,
            upload_limit: info.up_rate_limit,
            alt_speed_enabled: alt,
            dht_nodes: info.dht_nodes,
            connection_status: info.connection_status,
            free_space_bytes: 0,
            active_torrents: 0,
            total_torrents: 0,
        })
    }

    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        if let Some(dl) = limits.download_limit {
            self.post_form(
                "/api/v2/transfer/setDownloadLimit",
                &[("limit", dl.to_string())],
            )
            .await?;
        }
        if let Some(up) = limits.upload_limit {
            self.post_form(
                "/api/v2/transfer/setUploadLimit",
                &[("limit", up.to_string())],
            )
            .await?;
        }
        Ok(())
    }

    async fn toggle_alt_speed(&self) -> Result<bool> {
        self.post_form("/api/v2/transfer/toggleSpeedLimitsMode", &[])
            .await?;
        let bytes = self.get_bytes("/api/v2/transfer/speedLimitsMode").await?;
        Ok(String::from_utf8_lossy(&bytes).trim() == "1")
    }

    async fn get_preferences(&self) -> Result<PreferencesMap> {
        self.get_json("/api/v2/app/preferences").await
    }

    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        let json_str = serde_json::to_string(&prefs)?;
        self.post_form("/api/v2/app/setPreferences", &[("json", json_str)])
            .await?;
        Ok(())
    }

    async fn get_logs(&self, limit: usize) -> Result<Vec<LogEntry>> {
        #[derive(Deserialize)]
        struct QbLog {
            id: i64,
            message: String,
            timestamp: i64,
            #[serde(rename = "type")]
            kind: i32,
        }
        let items: Vec<QbLog> = self
            .get_json("/api/v2/log/main?normal=true&info=true&warning=true&critical=true")
            .await?;
        let mut out: Vec<LogEntry> = items
            .into_iter()
            .map(|l| LogEntry {
                id: l.id,
                timestamp: l.timestamp,
                level: match l.kind {
                    4 => "warning",
                    8 => "critical",
                    _ => "info",
                }
                .to_string(),
                message: redact_string(&l.message),
            })
            .collect();
        if limit > 0 && out.len() > limit {
            out = out.split_off(out.len() - limit);
        }
        Ok(out)
    }

    async fn get_peer_logs(&self, limit: usize) -> Result<Vec<PeerLogEntry>> {
        #[derive(Deserialize)]
        struct QbPeerLog {
            id: i64,
            ip: String,
            timestamp: i64,
            blocked: bool,
            reason: String,
        }
        let items: Vec<QbPeerLog> = self.get_json("/api/v2/log/peers").await?;
        let mut out: Vec<PeerLogEntry> = items
            .into_iter()
            .map(|l| PeerLogEntry {
                id: l.id,
                ip: l.ip,
                timestamp: l.timestamp,
                blocked: l.blocked,
                reason: l.reason,
            })
            .collect();
        if limit > 0 && out.len() > limit {
            out = out.split_off(out.len() - limit);
        }
        Ok(out)
    }

    async fn shutdown_app(&self) -> Result<()> {
        self.post_form("/api/v2/app/shutdown", &[]).await?;
        Ok(())
    }

    // --- 1:1 Remote RSS ---
    async fn list_remote_rss_feeds(&self) -> Result<Vec<RssFeed>> {
        let tree: serde_json::Value = self.get_json("/api/v2/rss/items?withData=false").await?;
        let mut feeds = Vec::new();
        walk_qb_rss("", &tree, &mut feeds);
        Ok(feeds)
    }

    async fn add_remote_rss_folder(&self, path: &str) -> Result<()> {
        self.post_form("/api/v2/rss/addFolder", &[("path", path.to_string())])
            .await?;
        Ok(())
    }

    async fn add_remote_rss_feed(&self, url: &str, path: &str) -> Result<()> {
        let mut params = vec![("url", url.to_string())];
        if !path.is_empty() {
            params.push(("path", path.to_string()));
        }
        self.post_form("/api/v2/rss/addFeed", &params).await?;
        Ok(())
    }

    async fn remove_remote_rss_item(&self, path: &str) -> Result<()> {
        self.post_form("/api/v2/rss/removeItem", &[("path", path.to_string())])
            .await?;
        Ok(())
    }

    async fn move_remote_rss_item(&self, item_path: &str, dest_path: &str) -> Result<()> {
        self.post_form(
            "/api/v2/rss/moveItem",
            &[
                ("itemPath", item_path.to_string()),
                ("destPath", dest_path.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn refresh_remote_rss_item(&self, path: &str) -> Result<()> {
        self.post_form("/api/v2/rss/refreshItem", &[("itemPath", path.to_string())])
            .await?;
        Ok(())
    }

    async fn mark_remote_rss_read(&self, item_path: &str, article_id: Option<&str>) -> Result<()> {
        let mut params = vec![("itemPath", item_path.to_string())];
        if let Some(aid) = article_id {
            params.push(("articleId", aid.to_string()));
        }
        self.post_form("/api/v2/rss/markAsRead", &params).await?;
        Ok(())
    }

    async fn list_remote_rss_rules(&self) -> Result<Vec<RssRule>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct QbRule {
            #[serde(default)]
            enabled: bool,
            #[serde(default)]
            must_contain: String,
            #[serde(default)]
            must_not_contain: String,
            #[serde(default)]
            use_regex: bool,
            #[serde(default)]
            episode_filter: String,
            #[serde(default)]
            smart_filter: bool,
            #[serde(default)]
            affected_feeds: Vec<String>,
            #[serde(default)]
            save_path: String,
            #[serde(default)]
            assigned_category: String,
            #[serde(default)]
            add_paused: bool,
            #[serde(default)]
            ignore_days: u32,
        }
        let m: HashMap<String, QbRule> = self.get_json("/api/v2/rss/rules").await?;
        Ok(m.into_iter()
            .map(|(name, r)| RssRule {
                name,
                enabled: r.enabled,
                feeds: r
                    .affected_feeds
                    .into_iter()
                    .map(|u| redact_url(&u))
                    .collect(),
                must_contain: r.must_contain,
                must_not_contain: r.must_not_contain,
                use_regex: r.use_regex,
                episode_filter: r.episode_filter,
                smart_filter: r.smart_filter,
                min_size_bytes: 0,
                max_size_bytes: 0,
                freeleech_only: false,
                assigned_category: r.assigned_category,
                tags: Vec::new(),
                save_path: r.save_path,
                target_profile: self.opts.profile.clone(),
                add_paused: r.add_paused,
                ignore_days: r.ignore_days,
            })
            .collect())
    }

    async fn set_remote_rss_rule(&self, rule: &RssRule) -> Result<()> {
        let def = serde_json::json!({
            "enabled": rule.enabled,
            "mustContain": rule.must_contain,
            "mustNotContain": rule.must_not_contain,
            "useRegex": rule.use_regex,
            "episodeFilter": rule.episode_filter,
            "smartFilter": rule.smart_filter,
            "affectedFeeds": rule.feeds,
            "savePath": rule.save_path,
            "assignedCategory": rule.assigned_category,
            "addPaused": rule.add_paused,
            "ignoreDays": rule.ignore_days,
        });
        self.post_form(
            "/api/v2/rss/setRule",
            &[
                ("ruleName", rule.name.clone()),
                ("ruleDef", def.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn rename_remote_rss_rule(&self, old_name: &str, new_name: &str) -> Result<()> {
        self.post_form(
            "/api/v2/rss/renameRule",
            &[
                ("ruleName", old_name.to_string()),
                ("newRuleName", new_name.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    async fn remove_remote_rss_rule(&self, name: &str) -> Result<()> {
        self.post_form("/api/v2/rss/removeRule", &[("ruleName", name.to_string())])
            .await?;
        Ok(())
    }

    async fn matching_remote_rss_articles(
        &self,
        rule_name: &str,
    ) -> Result<HashMap<String, Vec<String>>> {
        self.get_json(&format!(
            "/api/v2/rss/matchingArticles?ruleName={}",
            urlencoding::encode(rule_name)
        ))
        .await
    }

    // --- 1:1 Search Plugins ---
    async fn search_remote(
        &self,
        query: &str,
        category: &str,
        limit: usize,
    ) -> Result<Vec<SearchResult>> {
        let cat = if category.is_empty() { "all" } else { category };
        let start_text = self
            .post_form(
                "/api/v2/search/start",
                &[
                    ("pattern", query.to_string()),
                    ("plugins", "enabled".to_string()),
                    ("category", cat.to_string()),
                ],
            )
            .await?;
        let started: serde_json::Value = serde_json::from_str(&start_text)?;
        let job_id = started.get("id").and_then(|v| v.as_i64()).unwrap_or(0);

        for _ in 0..24 {
            if let Ok(st) = self
                .get_json::<Vec<serde_json::Value>>(&format!("/api/v2/search/status?id={job_id}"))
                .await
                && st
                    .first()
                    .and_then(|v| v.get("status"))
                    .and_then(|s| s.as_str())
                    == Some("Stopped")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        #[derive(Deserialize)]
        struct ResWrap {
            #[serde(default)]
            results: Vec<QbSearchHit>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct QbSearchHit {
            file_name: String,
            file_url: String,
            #[serde(default)]
            file_size: u64,
            #[serde(default)]
            nb_seeders: i64,
            #[serde(default)]
            nb_leechers: i64,
            #[serde(default)]
            site_url: String,
            #[serde(default)]
            descr_link: String,
        }

        let res_url = if limit > 0 {
            format!("/api/v2/search/results?id={job_id}&limit={limit}")
        } else {
            format!("/api/v2/search/results?id={job_id}")
        };
        let wrap: ResWrap = self.get_json(&res_url).await?;
        let _ = self
            .post_form("/api/v2/search/delete", &[("id", job_id.to_string())])
            .await;

        Ok(wrap
            .results
            .into_iter()
            .map(|r| {
                let is_mag = r.file_url.to_ascii_lowercase().starts_with("magnet:?");
                SearchResult {
                    search_result_id: None,
                    title: r.file_name,
                    indexer: r.site_url,
                    source_type: "qbittorrent-plugin".into(),
                    info_hash: String::new(),
                    magnet_uri: if is_mag {
                        r.file_url.clone()
                    } else {
                        String::new()
                    },
                    download_url: if is_mag { String::new() } else { r.file_url },
                    details_url: redact_url(&r.descr_link),
                    size: r.file_size,
                    seeders: r.nb_seeders.max(0) as u64,
                    leechers: r.nb_leechers.max(0) as u64,
                    category: String::new(),
                    published_at: None,
                    freeleech: false,
                    download_factor: 1.0,
                    upload_factor: 1.0,
                    private: false,
                    release: None,
                    score: 0.0,
                    score_reasons: Vec::new(),
                }
            })
            .collect())
    }

    async fn list_search_plugins(&self) -> Result<Vec<SearchPlugin>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct QbPlugin {
            name: String,
            #[serde(default)]
            full_name: String,
            #[serde(default)]
            enabled: bool,
            #[serde(default)]
            url: String,
            #[serde(default)]
            version: String,
            #[serde(default)]
            supported_categories: Vec<serde_json::Value>,
        }
        let items: Vec<QbPlugin> = self.get_json("/api/v2/search/plugins").await?;
        Ok(items
            .into_iter()
            .map(|p| SearchPlugin {
                name: p.name,
                full_name: p.full_name,
                enabled: p.enabled,
                url: p.url,
                version: p.version,
                supported_categories: p
                    .supported_categories
                    .into_iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(String::from)
                            .or_else(|| v.get("id").and_then(|s| s.as_str()).map(String::from))
                    })
                    .collect(),
            })
            .collect())
    }

    async fn install_search_plugins(&self, sources: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/search/installPlugin",
            &[("sources", sources.join("|"))],
        )
        .await?;
        Ok(())
    }

    async fn uninstall_search_plugins(&self, names: &[String]) -> Result<()> {
        self.post_form(
            "/api/v2/search/uninstallPlugin",
            &[("names", names.join("|"))],
        )
        .await?;
        Ok(())
    }

    async fn enable_search_plugins(&self, names: &[String], enable: bool) -> Result<()> {
        self.post_form(
            "/api/v2/search/enablePlugin",
            &[("names", names.join("|")), ("enable", enable.to_string())],
        )
        .await?;
        Ok(())
    }

    async fn update_search_plugins(&self) -> Result<()> {
        self.post_form("/api/v2/search/updatePlugins", &[]).await?;
        Ok(())
    }
}

impl SessionState {
    fn clone_summary(&self) -> (String, String) {
        (self.app_version.clone(), self.webapi_version.clone())
    }
}

fn walk_qb_rss(prefix: &str, val: &serde_json::Value, out: &mut Vec<RssFeed>) {
    let Some(map) = val.as_object() else { return };
    for (k, v) in map {
        let Some(sub) = v.as_object() else { continue };
        let name = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}/{k}")
        };
        if let Some(u) = sub.get("url").and_then(|s| s.as_str()) {
            out.push(RssFeed {
                name,
                url: redact_url(u),
                enabled: true,
                profile: None,
                uid: sub.get("uid").and_then(|s| s.as_str()).map(String::from),
                last_error: None,
            });
        } else {
            walk_qb_rss(&name, v, out);
        }
    }
}

fn convert_qb_torrent(profile: &str, it: QbTorrent) -> Torrent {
    let tags: Vec<String> = it
        .tags
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let state = match it.state.as_str() {
        "downloading" | "forcedDL" => TorrentState::Downloading,
        "uploading" | "forcedUP" => TorrentState::Seeding,
        "stoppedDL" | "stoppedUP" => TorrentState::Stopped,
        "pausedDL" | "pausedUP" => TorrentState::Paused,
        "checkingDL" | "checkingUP" | "checkingResumeData" => TorrentState::Checking,
        "queuedDL" => TorrentState::QueuedDl,
        "queuedUP" => TorrentState::QueuedUp,
        "stalledDL" => TorrentState::StalledDl,
        "stalledUP" => TorrentState::StalledUp,
        "metaDL" | "forcedMetaDL" => TorrentState::Metadata,
        "moving" => TorrentState::Moving,
        "error" | "missingFiles" => TorrentState::Error,
        _ => TorrentState::Unknown,
    };
    redact_torrent(Torrent {
        profile: profile.to_string(),
        backend_kind: BackendKind::Qbittorrent,
        hash: it.hash.to_ascii_lowercase(),
        hash_v2: if it.infohash_v2.is_empty() {
            None
        } else {
            Some(it.infohash_v2.to_ascii_lowercase())
        },
        name: it.name,
        state,
        raw_state: it.state,
        progress: it.progress,
        size: it.size,
        total_size: if it.total_size > 0 {
            it.total_size
        } else {
            it.size
        },
        downloaded: it.downloaded,
        uploaded: it.uploaded,
        downloaded_session: it.downloaded_session,
        uploaded_session: it.uploaded_session,
        amount_left: it.amount_left,
        download_speed: it.dlspeed,
        upload_speed: it.upspeed,
        ratio: it.ratio,
        eta: it.eta,
        num_seeds: it.num_seeds,
        num_leeches: it.num_leechs,
        total_seeds: it.num_complete,
        total_leeches: it.num_incomplete,
        availability: it.availability,
        priority: it.priority,
        category: it.category,
        tags,
        save_path: it.save_path,
        download_path: it.download_path,
        content_path: it.content_path,
        tracker: it.tracker,
        private: it.private,
        sequential: it.seq_dl,
        first_last_prio: it.f_l_piece_prio,
        force_start: it.force_start,
        super_seeding: it.super_seeding,
        auto_tmm: it.auto_tmm,
        download_limit: it.dl_limit,
        upload_limit: it.up_limit,
        ratio_limit: it.ratio_limit,
        seeding_time_limit: it.seeding_time_limit,
        inactive_seeding_time_limit: it.inactive_seeding_time_limit,
        seeding_time: it.seeding_time,
        time_active: it.time_active,
        added_at: it.added_on,
        completed_at: it.completion_on,
        last_activity: it.last_activity,
        magnet_uri: it.magnet_uri,
        comment: it.comment,
        error: String::new(),
    })
}

fn map_qb_filter(st: &str) -> String {
    match st.to_ascii_lowercase().as_str() {
        "stopped" | "paused" => "stopped".into(),
        "seeding" => "seeding".into(),
        "downloading" => "downloading".into(),
        "completed" => "completed".into(),
        "active" => "active".into(),
        "stalled" => "stalled".into(),
        "errored" | "error" => "errored".into(),
        other => other.into(),
    }
}

fn map_qb_sort(s: &str) -> String {
    match s.to_ascii_lowercase().as_str() {
        "dl_speed" | "download_speed" => "dlspeed".into(),
        "up_speed" | "upload_speed" => "upspeed".into(),
        "added_at" | "added_on" => "added_on".into(),
        other => other.into(),
    }
}

fn is_at_least_version(ver: &str, major: u32, minor: u32, patch: u32) -> bool {
    let parts: Vec<u32> = ver
        .trim()
        .trim_start_matches('v')
        .split('.')
        .take(3)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let maj = parts.first().copied().unwrap_or(0);
    let min = parts.get(1).copied().unwrap_or(0);
    let pat = parts.get(2).copied().unwrap_or(0);
    (maj, min, pat) >= (major, minor, patch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::Mutex as StdMutex;
    use tokio::net::TcpListener;

    async fn run_qb_contract(webapi_ver: &'static str, expect_stop: &str, expect_start: &str) {
        let called = Arc::new(StdMutex::new(Vec::<String>::new()));
        let c1 = called.clone();
        let c2 = called.clone();
        let c3 = called.clone();
        let c4 = called.clone();

        let app = Router::new()
            .route("/api/v2/auth/login", post(|| async { "Ok." }))
            .route("/api/v2/app/version", get(|| async { "v5.0.3" }))
            .route(
                "/api/v2/app/webapiVersion",
                get(move || async move { webapi_ver }),
            )
            .route(
                "/api/v2/torrents/info",
                get(|| async {
                    Json(serde_json::json!([{
                        "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                        "name": "Dune.2024.2160p.REMUX",
                        "state": "uploading",
                        "progress": 1.0,
                        "size": 50000000000u64,
                        "tracker": "https://pt.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef",
                        "tags": "pt, hr",
                        "private": true
                    }]))
                }),
            )
            .route(
                "/api/v2/torrents/stop",
                post(move || {
                    let c = c1.clone();
                    async move {
                        c.lock().unwrap().push("/api/v2/torrents/stop".into());
                        "Ok"
                    }
                }),
            )
            .route(
                "/api/v2/torrents/start",
                post(move || {
                    let c = c2.clone();
                    async move {
                        c.lock().unwrap().push("/api/v2/torrents/start".into());
                        "Ok"
                    }
                }),
            )
            .route(
                "/api/v2/torrents/pause",
                post(move || {
                    let c = c3.clone();
                    async move {
                        c.lock().unwrap().push("/api/v2/torrents/pause".into());
                        "Ok"
                    }
                }),
            )
            .route(
                "/api/v2/torrents/resume",
                post(move || {
                    let c = c4.clone();
                    async move {
                        c.lock().unwrap().push("/api/v2/torrents/resume".into());
                        "Ok"
                    }
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let cl = QbittorrentClient::new(QbOptions {
            profile: "qb".into(),
            base_url: format!("http://{addr}"),
            username: "admin".into(),
            password: "pw".into(),
            bearer_token: String::new(),
            timeout_sec: 10,
            insecure_tls: false,
        })
        .unwrap();

        let list = cl.list_torrents(&ListFilter::default()).await.unwrap();
        assert_eq!(list.len(), 1);
        assert!(!list[0].tracker.contains("0123456789abcdef"));

        cl.stop_torrents(&[list[0].hash.clone()]).await.unwrap();
        cl.start_torrents(&[list[0].hash.clone()]).await.unwrap();

        let hit = called.lock().unwrap();
        assert!(hit.contains(&expect_stop.to_string()));
        assert!(hit.contains(&expect_start.to_string()));
    }

    #[tokio::test]
    async fn supports_qbittorrent_v5_and_v4_apis() {
        run_qb_contract("2.11.2", "/api/v2/torrents/stop", "/api/v2/torrents/start").await;
        run_qb_contract("2.9.3", "/api/v2/torrents/pause", "/api/v2/torrents/resume").await;
    }
}
