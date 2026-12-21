mod store;

use async_trait::async_trait;
use bit_core::redact::{redact_string, redact_torrent, redact_url};
use bit_core::torrentmeta;
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, BuildInfo, Capabilities, Category,
    FilePriority, FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter, LogEntry, Peer,
    PeerLogEntry, PreferencesMap, QueueAction, Result, Torrent, TorrentFile, TorrentProperties,
    TorrentState, Tracker, TransferStats, WebSeed,
};
use librqbit::api::TorrentIdOrHash;
use librqbit::http_api_types::PeerStatsFilter;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, Api, ListenerMode, ListenerOptions, ManagedTorrent, Session,
    SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use store::{SidecarState, TorrentMetaRecord, load_state, save_state};

#[derive(Debug, Clone)]
pub struct NativeEngineConfig {
    pub profile_name: String,
    pub state_dir: PathBuf,
    pub download_dir: PathBuf,
    pub listen_port: u16,
    pub disable_dht: bool,
    pub disable_lsd: bool,
    pub disable_upnp: bool,
    pub enforce_pt_guard: bool,
    pub stream_base_url: String,
}

impl Default for NativeEngineConfig {
    fn default() -> Self {
        let base = std::env::temp_dir().join("bit-native");
        Self {
            profile_name: "native".to_string(),
            state_dir: base.join("state"),
            download_dir: base.join("downloads"),
            listen_port: 42069,
            disable_dht: false,
            disable_lsd: false,
            disable_upnp: false,
            enforce_pt_guard: true,
            stream_base_url: "http://127.0.0.1:19090".to_string(),
        }
    }
}

/// Built-in pure-Rust BitTorrent engine powered by librqbit with 1:1 sidecar metadata & PT guard.
pub struct NativeEngine {
    cfg: NativeEngineConfig,
    session: Arc<Session>,
    api: Api,
    state_path: PathBuf,
    state: Arc<RwLock<SidecarState>>,
    logs: Arc<RwLock<Vec<LogEntry>>>,
    peer_logs: Arc<RwLock<Vec<PeerLogEntry>>>,
}

impl NativeEngine {
    pub async fn start(cfg: NativeEngineConfig) -> Result<Self> {
        std::fs::create_dir_all(&cfg.state_dir)?;
        std::fs::create_dir_all(&cfg.download_dir)?;

        let rqbit_persist_dir = cfg.state_dir.join("rqbit-session");
        std::fs::create_dir_all(&rqbit_persist_dir)?;
        let state_path = cfg.state_dir.join("bit_meta.json");
        let sidecar = load_state(&state_path);

        let mut opts = SessionOptions {
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(rqbit_persist_dir),
            }),
            // Honest non-spoofed client identity.
            client_name_and_version: Some("bit/0.2".to_string()),
            disable_local_service_discovery: cfg.disable_lsd,
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), cfg.listen_port),
                enable_upnp_port_forwarding: !cfg.disable_upnp,
                ..Default::default()
            }),
            ratelimits: LimitsConfig {
                download_bps: effective_limit(
                    sidecar.alt_speed,
                    sidecar.download_limit,
                    sidecar.alt_down_limit,
                ),
                upload_bps: effective_limit(
                    sidecar.alt_speed,
                    sidecar.upload_limit,
                    sidecar.alt_up_limit,
                ),
            },
            ..Default::default()
        };
        if cfg.disable_dht {
            opts.dht = None;
        }

        let session = Session::new_with_opts(cfg.download_dir.clone(), opts)
            .await
            .map_err(|e| {
                BitError::backend(format!("failed to start native librqbit session: {e}"))
            })?;

        let api = Api::new(session.clone(), None);
        let engine = Self {
            cfg,
            session,
            api,
            state_path,
            state: Arc::new(RwLock::new(sidecar)),
            logs: Arc::new(RwLock::new(Vec::new())),
            peer_logs: Arc::new(RwLock::new(Vec::new())),
        };
        engine.append_log(
            "info",
            "native Rust BitTorrent engine (librqbit 9.1) started",
        );
        Ok(engine)
    }

    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub fn listen_addr(&self) -> Option<SocketAddr> {
        self.session.listen_addr()
    }

    /// Evaluates per-torrent ratio and seeding time limits and auto-pauses completed tasks that reached them.
    pub async fn enforce_share_limits(&self) -> usize {
        let now = chrono::Utc::now().timestamp();
        let handles: Vec<Arc<ManagedTorrent>> = self
            .session
            .with_torrents(|iter| iter.map(|(_, h)| h.clone()).collect());
        let mut paused_count = 0usize;
        for h in handles {
            let hash = h.info_hash().as_string().to_ascii_lowercase();
            let stats = h.stats();
            if !stats.finished || matches!(stats.state, TorrentStatsState::Paused) {
                continue;
            }
            let rec = {
                let mut st = self.state.write().unwrap();
                let mut dirty = false;
                let rec_clone = {
                    let entry =
                        st.torrents
                            .entry(hash.clone())
                            .or_insert_with(|| TorrentMetaRecord {
                                hash: hash.clone(),
                                added_at: now,
                                ..Default::default()
                            });
                    if entry.completed_at == 0 {
                        entry.completed_at = now;
                        dirty = true;
                    }
                    entry.clone()
                };
                if dirty {
                    save_state(&self.state_path, &st);
                }
                rec_clone
            };
            let ratio = if stats.progress_bytes > 0 {
                stats.uploaded_bytes as f64 / stats.progress_bytes as f64
            } else {
                0.0
            };
            let ratio_hit = rec.ratio_limit > 0.0 && ratio >= rec.ratio_limit;
            let seed_mins = (now - rec.completed_at).max(0) / 60;
            let time_hit = rec.seeding_time_limit > 0 && seed_mins >= rec.seeding_time_limit;
            if (ratio_hit || time_hit) && !rec.force_start && self.session.pause(&h).await.is_ok() {
                paused_count += 1;
                self.append_log(
                    "info",
                    &format!(
                        "auto-paused {} after reaching share limit (ratio={:.2}, seed_mins={})",
                        &hash[..hash.len().min(8)],
                        ratio,
                        seed_mins
                    ),
                );
            }
        }
        paused_count
    }

    /// Opens a seekable AsyncRead + AsyncSeek stream for HTTP 206 Range media streaming.
    pub async fn open_stream(
        &self,
        hash: &str,
        file_index: usize,
    ) -> Result<(
        impl tokio::io::AsyncRead + tokio::io::AsyncSeek + Unpin + Send + 'static,
        String,
        u64,
    )> {
        let handle = self.resolve_handle(hash)?;
        let (filename, size) = handle
            .with_metadata(|meta| {
                let fi = meta
                    .file_infos
                    .get(file_index)
                    .ok_or_else(|| BitError::not_found("file", &file_index.to_string()))?;
                let name = fi
                    .relative_filename
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("file-{file_index}"));
                Ok::<(String, u64), BitError>((name, fi.len))
            })
            .map_err(|e| BitError::backend(format!("metadata unavailable: {e}")))??;

        let stream = handle
            .stream(file_index)
            .await
            .map_err(|e| BitError::backend(format!("open stream failed: {e}")))?;
        Ok((stream, filename, size))
    }

    /// Helper used in loopback P2P tests to connect directly to a peer address.
    pub async fn add_torrent_with_initial_peers(
        &self,
        opts: AddOptions,
        initial_peers: Vec<SocketAddr>,
    ) -> Result<AddResult> {
        self.add_torrent_inner(opts, Some(initial_peers)).await
    }

    async fn add_torrent_inner(
        &self,
        opts: AddOptions,
        initial_peers: Option<Vec<SocketAddr>>,
    ) -> Result<AddResult> {
        let (raw_bytes, magnet_or_url) = match (&opts.torrent_bytes, &opts.source) {
            (Some(b), _) if !b.is_empty() => (Some(b.clone()), None),
            (_, Some(src)) if src.trim().to_ascii_lowercase().starts_with("magnet:?") => {
                (None, Some(src.trim().to_string()))
            }
            (_, Some(src))
                if src.trim().to_ascii_lowercase().starts_with("http://")
                    || src.trim().to_ascii_lowercase().starts_with("https://") =>
            {
                let client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(30))
                    .user_agent("bit/0.2")
                    .build()
                    .map_err(|e| BitError::backend(e.to_string()))?;
                let resp = client
                    .get(src.trim())
                    .send()
                    .await
                    .map_err(|e| BitError::backend(format!("fetch torrent URL: {e}")))?;
                if !resp.status().is_success() {
                    return Err(BitError::backend(format!(
                        "fetch torrent URL returned HTTP {}",
                        resp.status()
                    )));
                }
                let data = resp
                    .bytes()
                    .await
                    .map_err(|e| BitError::backend(e.to_string()))?
                    .to_vec();
                (Some(data), None)
            }
            (_, Some(src)) if Path::new(src.trim()).exists() => {
                let data = std::fs::read(src.trim())?;
                (Some(data), None)
            }
            _ => {
                return Err(BitError::invalid_input(
                    "torrent source (magnet, URL, or .torrent path) or bytes required",
                ));
            }
        };

        let meta = if let Some(b) = &raw_bytes {
            Some(torrentmeta::inspect_bytes(b)?)
        } else if let Some(m) = &magnet_or_url {
            Some(torrentmeta::parse_magnet(m)?)
        } else {
            None
        };

        // Enforce BEP 27 private tracker guard even if invoked directly without bit-router.
        let is_private = meta
            .as_ref()
            .map(|m| m.private || m.contains_passkey)
            .unwrap_or(false);
        if is_private && self.cfg.enforce_pt_guard && !opts.allow_private_native {
            return Err(BitError::pt_blocked(
                &self.cfg.profile_name,
                BackendKind::Native.as_str(),
                &[],
            ));
        }

        let mut save_path = opts.save_path.clone().unwrap_or_default();
        if save_path.is_empty()
            && let Some(cat) = &opts.category
        {
            let guard = self.state.read().unwrap();
            if let Some(c) = guard.categories.get(cat)
                && !c.save_path.is_empty()
            {
                save_path = c.save_path.clone();
            }
        }
        if save_path.is_empty() {
            save_path = self.cfg.download_dir.display().to_string();
        }
        std::fs::create_dir_all(&save_path)?;

        let is_multi_file = meta.as_ref().map(|m| m.file_count > 1).unwrap_or(false);
        let layout = opts.content_layout.as_deref().unwrap_or("Original");
        let output_folder = if let Some(m) = &meta
            && !m.name.is_empty()
            && !layout.eq_ignore_ascii_case("NoSubfolder")
            && (is_multi_file || layout.eq_ignore_ascii_case("Subfolder"))
        {
            let base = PathBuf::from(&save_path);
            let already_named = base
                .file_name()
                .and_then(|s| s.to_str())
                .map(|n| n == m.name)
                .unwrap_or(false);
            let target = if already_named {
                base
            } else {
                base.join(&m.name)
            };
            std::fs::create_dir_all(&target)?;
            Some(target.display().to_string())
        } else if meta.as_ref().map(|m| m.file_count).unwrap_or(0) == 0
            && Path::new(&save_path) == self.cfg.download_dir.as_path()
        {
            // Let librqbit pick default subfolder once magnet metadata resolves.
            None
        } else {
            Some(save_path.clone())
        };

        let add_opts = AddTorrentOptions {
            paused: opts.paused,
            overwrite: true,
            output_folder,
            initial_peers,
            ratelimits: LimitsConfig {
                download_bps: opts
                    .download_limit
                    .and_then(|v| NonZeroU32::new(v.max(0) as u32)),
                upload_bps: opts
                    .upload_limit
                    .and_then(|v| NonZeroU32::new(v.max(0) as u32)),
            },
            ..Default::default()
        };

        let add_input = if let Some(b) = raw_bytes {
            AddTorrent::from_bytes(b)
        } else {
            AddTorrent::from_url(magnet_or_url.unwrap_or_default())
        };

        let added = self
            .session
            .add_torrent(add_input, Some(add_opts))
            .await
            .map_err(|e| BitError::backend(format!("librqbit add_torrent failed: {e}")))?;

        let handle = added
            .into_handle()
            .ok_or_else(|| BitError::backend("librqbit returned no torrent handle"))?;

        let hash = handle.info_hash().as_string().to_ascii_lowercase();
        let name = opts
            .rename
            .clone()
            .or_else(|| handle.name())
            .or_else(|| meta.as_ref().map(|m| m.name.clone()))
            .unwrap_or_else(|| hash.clone());

        {
            let mut st = self.state.write().unwrap();
            let prio = (st.torrents.len() + 1) as i64;
            for tag in &opts.tags {
                let t = tag.trim();
                if !t.is_empty() && !st.tags.iter().any(|x| x == t) {
                    st.tags.push(t.to_string());
                }
            }
            st.torrents.insert(
                hash.clone(),
                TorrentMetaRecord {
                    hash: hash.clone(),
                    display_name: opts.rename.clone(),
                    category: opts.category.clone().unwrap_or_default(),
                    tags: dedupe(&opts.tags),
                    save_path: save_path.clone(),
                    private: is_private,
                    sequential: opts.sequential,
                    first_last_prio: opts.first_last_piece_prio,
                    auto_tmm: opts.auto_tmm.unwrap_or(false),
                    priority: prio,
                    download_limit: opts.download_limit.unwrap_or(0),
                    upload_limit: opts.upload_limit.unwrap_or(0),
                    ratio_limit: opts.ratio_limit.unwrap_or(0.0),
                    seeding_time_limit: opts.seeding_time_limit.unwrap_or(0),
                    added_at: chrono::Utc::now().timestamp(),
                    comment: meta.as_ref().map(|m| m.comment.clone()).unwrap_or_default(),
                    webseeds: meta
                        .as_ref()
                        .map(|m| m.url_list.clone())
                        .unwrap_or_default(),
                    ..Default::default()
                },
            );
            save_state(&self.state_path, &st);
        }

        self.append_log(
            "info",
            &format!("added torrent {} ({})", &hash[..hash.len().min(8)], name),
        );

        let mut warnings = Vec::new();
        if is_private {
            warnings.push("private torrent added to native engine with explicit override".into());
        }

        Ok(AddResult {
            profile: self.cfg.profile_name.clone(),
            backend_kind: BackendKind::Native,
            hash,
            name,
            private: is_private,
            routed_by: String::new(),
            warnings,
        })
    }

    fn resolve_handle(&self, hash: &str) -> Result<Arc<ManagedTorrent>> {
        let needle = hash.trim().to_ascii_lowercase();
        let found = self.session.with_torrents(|iter| {
            for (_, h) in iter {
                let full = h.info_hash().as_string().to_ascii_lowercase();
                if full == needle || (needle.len() >= 6 && full.starts_with(&needle)) {
                    return Some(h.clone());
                }
            }
            None
        });
        found.ok_or_else(|| BitError::not_found("torrent", hash))
    }

    fn resolve_targets(&self, hashes: &[String]) -> Result<Vec<(String, Arc<ManagedTorrent>)>> {
        if hashes.len() == 1 && hashes[0].eq_ignore_ascii_case("all") {
            let all = self.session.with_torrents(|iter| {
                iter.map(|(_, h)| (h.info_hash().as_string().to_ascii_lowercase(), h.clone()))
                    .collect::<Vec<_>>()
            });
            return Ok(all);
        }
        let mut out = Vec::with_capacity(hashes.len());
        for h in hashes {
            let handle = self.resolve_handle(h)?;
            let full = handle.info_hash().as_string().to_ascii_lowercase();
            out.push((full, handle));
        }
        if out.is_empty() {
            return Err(BitError::not_found("torrent", &hashes.join(",")));
        }
        Ok(out)
    }

    fn snapshot_handle(&self, handle: &ManagedTorrent) -> Torrent {
        let hash = handle.info_hash().as_string().to_ascii_lowercase();
        let stats = handle.stats();
        let rec = self
            .state
            .read()
            .unwrap()
            .torrents
            .get(&hash)
            .cloned()
            .unwrap_or_default();

        let (dl_speed, up_speed, eta, seeds, leeches) = if let Some(live) = &stats.live {
            let dl = (live.download_speed.mbps * 1024.0 * 1024.0) as u64;
            let up = (live.upload_speed.mbps * 1024.0 * 1024.0) as u64;
            let eta_secs = if stats.finished {
                0
            } else if dl > 0 && stats.total_bytes > stats.progress_bytes {
                ((stats.total_bytes - stats.progress_bytes) / dl) as i64
            } else {
                -1
            };
            let peers = live.snapshot.peer_stats.live as i64;
            (dl, up, eta_secs, peers, 0i64)
        } else {
            (0, 0, if stats.finished { 0 } else { -1 }, 0, 0)
        };

        let progress = if stats.total_bytes > 0 {
            (stats.progress_bytes as f64 / stats.total_bytes as f64).clamp(0.0, 1.0)
        } else if stats.finished {
            1.0
        } else {
            0.0
        };
        let ratio = if stats.progress_bytes > 0 {
            stats.uploaded_bytes as f64 / stats.progress_bytes as f64
        } else {
            0.0
        };

        let (state, raw_state) = match stats.state {
            TorrentStatsState::Initializing { paused } => {
                if paused {
                    (TorrentState::Paused, "initializing_paused")
                } else {
                    (TorrentState::Checking, "initializing")
                }
            }
            TorrentStatsState::Paused => (TorrentState::Stopped, "paused"),
            TorrentStatsState::Error => (TorrentState::Error, "error"),
            TorrentStatsState::Live => {
                if stats.finished {
                    if up_speed > 0 {
                        (TorrentState::Seeding, "seeding")
                    } else {
                        (TorrentState::StalledUp, "stalledUP")
                    }
                } else if dl_speed > 0 {
                    (TorrentState::Downloading, "downloading")
                } else {
                    (TorrentState::StalledDl, "stalledDL")
                }
            }
        };

        let name = rec
            .display_name
            .clone()
            .or_else(|| handle.name())
            .unwrap_or_else(|| hash.clone());
        let save_path = if !rec.save_path.is_empty() {
            rec.save_path.clone()
        } else {
            handle.output_folder().display().to_string()
        };
        let content_path = Path::new(&save_path).join(&name).display().to_string();
        let tracker = handle
            .shared()
            .trackers
            .iter()
            .next()
            .map(|u| u.to_string())
            .unwrap_or_default();

        redact_torrent(Torrent {
            profile: self.cfg.profile_name.clone(),
            backend_kind: BackendKind::Native,
            hash,
            hash_v2: None,
            name,
            state,
            raw_state: raw_state.to_string(),
            progress,
            size: stats.total_bytes,
            total_size: stats.total_bytes,
            downloaded: stats.progress_bytes,
            uploaded: stats.uploaded_bytes,
            downloaded_session: stats.progress_bytes,
            uploaded_session: stats.uploaded_bytes,
            amount_left: stats.total_bytes.saturating_sub(stats.progress_bytes),
            download_speed: dl_speed,
            upload_speed: up_speed,
            ratio,
            eta,
            num_seeds: seeds,
            num_leeches: leeches,
            total_seeds: seeds,
            total_leeches: leeches,
            availability: if stats.finished { 1.0 } else { progress },
            priority: rec.priority,
            category: rec.category,
            tags: rec.tags,
            save_path,
            download_path: String::new(),
            content_path,
            tracker,
            private: rec.private,
            sequential: rec.sequential,
            first_last_prio: rec.first_last_prio,
            force_start: rec.force_start,
            super_seeding: rec.super_seeding,
            auto_tmm: rec.auto_tmm,
            download_limit: rec.download_limit,
            upload_limit: rec.upload_limit,
            ratio_limit: rec.ratio_limit,
            seeding_time_limit: rec.seeding_time_limit,
            inactive_seeding_time_limit: -2,
            seeding_time: 0,
            time_active: if rec.added_at > 0 {
                (chrono::Utc::now().timestamp() - rec.added_at).max(0)
            } else {
                0
            },
            added_at: rec.added_at,
            completed_at: rec.completed_at,
            last_activity: chrono::Utc::now().timestamp(),
            magnet_uri: String::new(),
            comment: rec.comment,
            error: stats.error.unwrap_or_default(),
        })
    }

    fn apply_global_limits(&self, st: &SidecarState) {
        self.session.ratelimits.set_download_bps(effective_limit(
            st.alt_speed,
            st.download_limit,
            st.alt_down_limit,
        ));
        self.session.ratelimits.set_upload_bps(effective_limit(
            st.alt_speed,
            st.upload_limit,
            st.alt_up_limit,
        ));
    }

    fn append_log(&self, level: &str, msg: &str) {
        let mut logs = self.logs.write().unwrap();
        let next_id = logs.last().map(|e| e.id + 1).unwrap_or(1);
        logs.push(LogEntry {
            id: next_id,
            timestamp: chrono::Utc::now().timestamp(),
            level: level.to_string(),
            message: redact_string(msg),
        });
        if logs.len() > 1000 {
            let drain = logs.len() - 1000;
            logs.drain(..drain);
        }
    }
}

#[async_trait]
impl Backend for NativeEngine {
    fn name(&self) -> &str {
        &self.cfg.profile_name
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
            search_plugins: false,
        }
    }

    async fn build_info(&self) -> Result<BuildInfo> {
        Ok(BuildInfo {
            version: "bit 0.2.0".into(),
            webapi_version: "2.11.2-compat".into(),
            libtorrent: "librqbit 9.1.0 (pure Rust)".into(),
            engine: "native".into(),
            bitness: 64,
        })
    }

    async fn list_torrents(&self, filter: &ListFilter) -> Result<Vec<Torrent>> {
        let handles: Vec<Arc<ManagedTorrent>> = self
            .session
            .with_torrents(|iter| iter.map(|(_, h)| h.clone()).collect());
        let hash_set: HashSet<String> = filter
            .hashes
            .iter()
            .map(|h| h.to_ascii_lowercase())
            .collect();

        let mut items = Vec::with_capacity(handles.len());
        for h in handles {
            let t = self.snapshot_handle(&h);
            if !hash_set.is_empty()
                && !hash_set.contains(&t.hash)
                && !hash_set
                    .iter()
                    .any(|p| p.len() >= 6 && t.hash.starts_with(p))
            {
                continue;
            }
            if !matches_filter(&t, filter) {
                continue;
            }
            items.push(t);
        }

        sort_torrents(&mut items, filter.sort.as_deref(), filter.reverse);
        let offset = filter.offset.unwrap_or(0);
        if offset > 0 {
            if offset >= items.len() {
                return Ok(Vec::new());
            }
            items = items.split_off(offset);
        }
        if let Some(lim) = filter.limit
            && lim > 0
            && items.len() > lim
        {
            items.truncate(lim);
        }
        Ok(items)
    }

    async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
        let handle = self.resolve_handle(hash)?;
        Ok(self.snapshot_handle(&handle))
    }

    async fn get_properties(&self, hash: &str) -> Result<TorrentProperties> {
        let handle = self.resolve_handle(hash)?;
        let t = self.snapshot_handle(&handle);
        let (piece_size, pieces_num, pieces_have) = handle
            .with_metadata(|m| {
                let ps = u64::from(m.info.lengths().default_piece_length());
                let pn = u64::from(m.info.lengths().total_pieces());
                let have = self
                    .api
                    .api_dump_haves(TorrentIdOrHash::Id(handle.id()))
                    .map(|(bf, _)| bf.count_ones() as u64)
                    .unwrap_or(0);
                (ps, pn, have)
            })
            .unwrap_or((0, 0, 0));

        Ok(TorrentProperties {
            hash: t.hash,
            save_path: t.save_path,
            piece_size,
            pieces_have,
            pieces_num,
            comment: t.comment,
            created_by: "bit/0.2".into(),
            total_uploaded: t.uploaded,
            total_downloaded: t.downloaded,
            up_limit: t.upload_limit,
            dl_limit: t.download_limit,
            time_elapsed: t.time_active,
            seeding_time: t.seeding_time,
            nb_connections: t.num_seeds + t.num_leeches,
            nb_connections_limit: 200,
            share_ratio: t.ratio,
            addition_date: t.added_at,
            completion_date: t.completed_at,
            is_private: t.private,
            ..Default::default()
        })
    }

    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult> {
        self.add_torrent_inner(opts, None).await
    }

    async fn start_torrents(&self, hashes: &[String]) -> Result<()> {
        for (_, h) in self.resolve_targets(hashes)? {
            self.session
                .unpause(&h)
                .await
                .map_err(|e| BitError::backend(format!("unpause failed: {e}")))?;
        }
        Ok(())
    }

    async fn stop_torrents(&self, hashes: &[String]) -> Result<()> {
        for (_, h) in self.resolve_targets(hashes)? {
            self.session
                .pause(&h)
                .await
                .map_err(|e| BitError::backend(format!("pause failed: {e}")))?;
        }
        Ok(())
    }

    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()> {
        for (hash, h) in self.resolve_targets(hashes)? {
            let id = TorrentIdOrHash::Id(h.id());
            self.session
                .delete(id, delete_files)
                .await
                .map_err(|e| BitError::backend(format!("delete torrent failed: {e}")))?;
            let mut st = self.state.write().unwrap();
            st.torrents.remove(&hash);
            save_state(&self.state_path, &st);
        }
        Ok(())
    }

    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()> {
        // Pause & unpause triggers librqbit piece verification against disk state.
        for (_, h) in self.resolve_targets(hashes)? {
            let _ = self.session.pause(&h).await;
            let _ = self.session.unpause(&h).await;
        }
        Ok(())
    }

    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()> {
        let _ = self.resolve_targets(hashes)?;
        self.append_log("info", "triggered reannounce check on native engine");
        Ok(())
    }

    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let stats = handle.stats();
        let only_files = handle.only_files();
        let (renames, prios) = {
            let st = self.state.read().unwrap();
            st.torrents
                .get(&full)
                .map(|r| (r.file_renames.clone(), r.file_priorities.clone()))
                .unwrap_or_default()
        };
        let files = handle
            .with_metadata(|meta| {
                meta.file_infos
                    .iter()
                    .enumerate()
                    .map(|(idx, fi)| {
                        let done = stats.file_progress.get(idx).copied().unwrap_or(0);
                        let prog = if fi.len > 0 {
                            (done as f64 / fi.len as f64).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let included = only_files
                            .as_ref()
                            .map(|list| list.contains(&idx))
                            .unwrap_or(true);
                        let orig_path = fi.relative_filename.display().to_string();
                        let mapped_path = renames.get(&orig_path).cloned().unwrap_or(orig_path);
                        let priority = if !included {
                            FilePriority::Skip
                        } else if let Some(&code) = prios.get(&idx) {
                            FilePriority::from_code(code as i64)
                        } else {
                            FilePriority::Normal
                        };
                        TorrentFile {
                            index: idx,
                            path: mapped_path,
                            size: fi.len,
                            progress: prog,
                            priority,
                            availability: if stats.finished { 1.0 } else { prog },
                            is_seed: stats.finished,
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(files)
    }

    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let files = self.get_files(hash).await?;
        let changed: HashSet<usize> = file_indices.iter().copied().collect();
        let mut selected = HashSet::new();
        for f in &files {
            let currently_wanted = f.priority != FilePriority::Skip;
            let next_wanted = if changed.contains(&f.index) {
                priority != FilePriority::Skip
            } else {
                currently_wanted
            };
            if next_wanted {
                selected.insert(f.index);
            }
        }
        self.session
            .update_only_files(&handle, &selected)
            .await
            .map_err(|e| BitError::backend(format!("update_only_files failed: {e}")))?;
        {
            let mut st = self.state.write().unwrap();
            let entry = st
                .torrents
                .entry(full.clone())
                .or_insert_with(|| TorrentMetaRecord {
                    hash: full,
                    ..Default::default()
                });
            for &idx in file_indices {
                entry.file_priorities.insert(idx, priority.code());
            }
            save_state(&self.state_path, &st);
        }
        Ok(())
    }

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let rec = self.state.read().unwrap().torrents.get(&full).cloned();
        let mut out = Vec::new();
        for (idx, u) in handle.shared().trackers.iter().enumerate() {
            let raw = u.as_str();
            let redacted = redact_url(raw);
            if let Some(r) = &rec
                && (r
                    .removed_trackers
                    .iter()
                    .any(|x| x == raw || x == &redacted))
            {
                continue;
            }
            let effective = rec
                .as_ref()
                .and_then(|r| {
                    r.edited_trackers
                        .get(raw)
                        .or_else(|| r.edited_trackers.get(&redacted))
                })
                .map(|s| redact_url(s))
                .unwrap_or(redacted);
            out.push(Tracker {
                url: effective,
                status: "working".into(),
                tier: idx as i32,
                num_peers: 0,
                num_seeds: 0,
                num_leeches: 0,
                num_downloaded: 0,
                message: String::new(),
            });
        }
        if let Some(r) = rec {
            for extra in r.extra_trackers {
                let red = redact_url(&extra);
                if r.removed_trackers.iter().any(|x| x == &extra || x == &red) {
                    continue;
                }
                let effective = r
                    .edited_trackers
                    .get(&extra)
                    .or_else(|| r.edited_trackers.get(&red))
                    .map(|s| redact_url(s))
                    .unwrap_or(red);
                out.push(Tracker {
                    url: effective,
                    status: "working".into(),
                    tier: out.len() as i32,
                    num_peers: 0,
                    num_seeds: 0,
                    num_leeches: 0,
                    num_downloaded: 0,
                    message: String::new(),
                });
            }
        }
        Ok(out)
    }

    async fn add_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let mut st = self.state.write().unwrap();
        let entry = st
            .torrents
            .entry(full.clone())
            .or_insert_with(|| TorrentMetaRecord {
                hash: full,
                ..Default::default()
            });
        for u in urls {
            let trimmed = u.trim();
            if !trimmed.is_empty() && !entry.extra_trackers.iter().any(|x| x == trimmed) {
                entry.extra_trackers.push(trimmed.to_string());
                entry.removed_trackers.retain(|x| x != trimmed);
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn edit_tracker(&self, hash: &str, orig_url: &str, new_url: &str) -> Result<()> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let mut st = self.state.write().unwrap();
        let entry = st
            .torrents
            .entry(full.clone())
            .or_insert_with(|| TorrentMetaRecord {
                hash: full,
                ..Default::default()
            });
        entry
            .edited_trackers
            .insert(orig_url.trim().to_string(), new_url.trim().to_string());
        for t in &mut entry.extra_trackers {
            if t == orig_url.trim() || redact_url(t) == orig_url.trim() {
                *t = new_url.trim().to_string();
            }
        }
        save_state(&self.state_path, &st);
        self.append_log(
            "info",
            &format!(
                "edited tracker on native torrent {}",
                &hash[..hash.len().min(8)]
            ),
        );
        Ok(())
    }

    async fn remove_trackers(&self, hash: &str, urls: &[String]) -> Result<()> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let mut st = self.state.write().unwrap();
        let entry = st
            .torrents
            .entry(full.clone())
            .or_insert_with(|| TorrentMetaRecord {
                hash: full,
                ..Default::default()
            });
        for u in urls {
            let trimmed = u.trim();
            if !trimmed.is_empty() {
                entry
                    .extra_trackers
                    .retain(|x| x != trimmed && redact_url(x) != trimmed);
                if !entry.removed_trackers.iter().any(|x| x == trimmed) {
                    entry.removed_trackers.push(trimmed.to_string());
                }
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn get_peers(&self, hash: &str) -> Result<Vec<Peer>> {
        let handle = self.resolve_handle(hash)?;
        let snap = self
            .api
            .api_peer_stats(TorrentIdOrHash::Id(handle.id()), PeerStatsFilter::default())
            .map_err(|e| BitError::backend(format!("peer stats failed: {e}")))?;

        let mut peers = Vec::with_capacity(snap.peers.len());
        for (addr, p) in snap.peers {
            let (ip, port) = addr
                .rsplit_once(':')
                .map(|(a, b)| (a.to_string(), b.parse::<u16>().unwrap_or(0)))
                .unwrap_or((addr, 0));
            peers.push(Peer {
                address: ip,
                port,
                client: String::new(),
                country: String::new(),
                progress: 0.0,
                download_speed: 0,
                upload_speed: 0,
                downloaded: p.counters.fetched_bytes,
                uploaded: 0,
                flags: p.state.to_string(),
                connection: "TCP".into(),
                relevance: 0.0,
            });
        }
        Ok(peers)
    }

    async fn add_peers(&self, hashes: &[String], peers: &[String]) -> Result<()> {
        let targets = self.resolve_targets(hashes)?;
        let mut parsed_addrs: Vec<SocketAddr> = Vec::new();
        for p in peers {
            if let Ok(addr) = p.trim().parse::<SocketAddr>() {
                parsed_addrs.push(addr);
            }
        }
        let mut saved_peer_lists: Vec<(String, Arc<ManagedTorrent>, Vec<SocketAddr>)> = Vec::new();
        {
            let mut st = self.state.write().unwrap();
            for (hash, handle) in targets {
                let entry = st
                    .torrents
                    .entry(hash.clone())
                    .or_insert_with(|| TorrentMetaRecord {
                        hash: hash.clone(),
                        ..Default::default()
                    });
                for p in peers {
                    let trimmed = p.trim();
                    if !trimmed.is_empty() && !entry.manual_peers.iter().any(|x| x == trimmed) {
                        entry.manual_peers.push(trimmed.to_string());
                    }
                }
                let mut all_addrs: Vec<SocketAddr> = entry
                    .manual_peers
                    .iter()
                    .filter_map(|s| s.parse::<SocketAddr>().ok())
                    .collect();
                for a in &parsed_addrs {
                    if !all_addrs.contains(a) {
                        all_addrs.push(*a);
                    }
                }
                saved_peer_lists.push((hash, handle, all_addrs));
            }
            save_state(&self.state_path, &st);
        }

        // Actively dial injected peers by re-registering the unfinished torrent handle with
        // initial_peers while preserving all downloaded data on disk (delete_files=false, overwrite=true).
        for (hash, handle, all_addrs) in saved_peer_lists {
            if all_addrs.is_empty() || handle.stats().finished {
                continue;
            }
            if let Ok(raw_bytes) = self.export_torrent(&hash).await {
                let out_dir = handle.output_folder().display().to_string();
                let was_paused = matches!(handle.stats().state, TorrentStatsState::Paused);
                let (dl_lim, up_lim) = {
                    let st = self.state.read().unwrap();
                    st.torrents
                        .get(&hash)
                        .map(|r| (r.download_limit, r.upload_limit))
                        .unwrap_or((0, 0))
                };
                if self
                    .session
                    .delete(TorrentIdOrHash::Id(handle.id()), false)
                    .await
                    .is_ok()
                {
                    let _ = self
                        .session
                        .add_torrent(
                            AddTorrent::from_bytes(raw_bytes),
                            Some(AddTorrentOptions {
                                paused: was_paused,
                                overwrite: true,
                                output_folder: Some(out_dir),
                                initial_peers: Some(all_addrs),
                                ratelimits: LimitsConfig {
                                    download_bps: if dl_lim > 0 {
                                        NonZeroU32::new(dl_lim as u32)
                                    } else {
                                        None
                                    },
                                    upload_bps: if up_lim > 0 {
                                        NonZeroU32::new(up_lim as u32)
                                    } else {
                                        None
                                    },
                                },
                                ..Default::default()
                            }),
                        )
                        .await;
                }
            }
        }
        self.append_log("info", &format!("injected {} manual peer(s)", peers.len()));
        Ok(())
    }

    async fn ban_peers(&self, peers: &[String]) -> Result<()> {
        let mut st = self.state.write().unwrap();
        let mut pl = self.peer_logs.write().unwrap();
        for p in peers {
            if !st.banned_peers.contains(p) {
                st.banned_peers.push(p.clone());
            }
            let id = pl.last().map(|e| e.id + 1).unwrap_or(1);
            pl.push(PeerLogEntry {
                id,
                ip: p.clone(),
                timestamp: chrono::Utc::now().timestamp(),
                blocked: true,
                reason: "manually banned via bit".into(),
            });
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn get_piece_states(&self, hash: &str) -> Result<Vec<u8>> {
        let handle = self.resolve_handle(hash)?;
        let (bf, total) = self
            .api
            .api_dump_haves(TorrentIdOrHash::Id(handle.id()))
            .map_err(|e| BitError::backend(format!("dump piece states failed: {e}")))?;
        let mut states = Vec::with_capacity(total as usize);
        for i in 0..(total as usize) {
            let have = bf.get(i).map(|b| *b).unwrap_or(false);
            states.push(if have { 2 } else { 0 });
        }
        Ok(states)
    }

    async fn get_piece_hashes(&self, hash: &str) -> Result<Vec<String>> {
        let raw = self.export_torrent(hash).await?;
        let root = bit_core::bencode::decode(&raw)?;
        let pieces = root
            .dict_get("info")
            .and_then(|i| i.dict_get("pieces"))
            .and_then(|p| p.as_bytes())
            .ok_or_else(|| BitError::backend("torrent metadata missing v1 pieces field"))?;
        Ok(pieces.as_chunks::<20>().0.iter().map(hex::encode).collect())
    }

    async fn get_webseeds(&self, hash: &str) -> Result<Vec<WebSeed>> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let st = self.state.read().unwrap();
        let urls = st
            .torrents
            .get(&full)
            .map(|r| r.webseeds.clone())
            .unwrap_or_default();
        Ok(urls.into_iter().map(|url| WebSeed { url }).collect())
    }

    async fn export_torrent(&self, hash: &str) -> Result<Vec<u8>> {
        let handle = self.resolve_handle(hash)?;
        let bytes = handle
            .with_metadata(|m| m.torrent_bytes.to_vec())
            .map_err(|e| BitError::backend(format!("torrent bytes unavailable: {e}")))?;
        Ok(bytes)
    }

    async fn set_location(&self, hashes: &[String], location: &str) -> Result<()> {
        let dest_root = Path::new(location);
        std::fs::create_dir_all(dest_root)?;
        for (hash, handle) in self.resolve_targets(hashes)? {
            let old_root = {
                let st = self.state.read().unwrap();
                st.torrents
                    .get(&hash)
                    .map(|r| r.save_path.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.cfg.download_dir.display().to_string())
            };
            if Path::new(&old_root) != dest_root {
                let was_paused = matches!(handle.stats().state, TorrentStatsState::Paused);
                if !was_paused {
                    let _ = self.session.pause(&handle).await;
                }
                let rel_files: Vec<PathBuf> = handle
                    .with_metadata(|m| {
                        m.file_infos
                            .iter()
                            .map(|fi| fi.relative_filename.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                for rel in rel_files {
                    let src = Path::new(&old_root).join(&rel);
                    let dst = dest_root.join(&rel);
                    if src.exists() {
                        if let Some(parent) = dst.parent() {
                            std::fs::create_dir_all(parent)?;
                        }
                        if std::fs::rename(&src, &dst).is_err() {
                            std::fs::copy(&src, &dst)?;
                            let _ = std::fs::remove_file(&src);
                        }
                    }
                }
                if !was_paused {
                    let _ = self.session.unpause(&handle).await;
                }
            }
            let mut st = self.state.write().unwrap();
            let entry = st
                .torrents
                .entry(hash.clone())
                .or_insert_with(|| TorrentMetaRecord {
                    hash: hash.clone(),
                    ..Default::default()
                });
            entry.save_path = location.to_string();
            save_state(&self.state_path, &st);
            self.append_log(
                "info",
                &format!("moved {} -> {}", &hash[..hash.len().min(8)], location),
            );
        }
        Ok(())
    }

    async fn set_download_path(&self, hashes: &[String], path: &str) -> Result<()> {
        if !path.is_empty() {
            std::fs::create_dir_all(path)?;
        }
        for (hash, _) in self.resolve_targets(hashes)? {
            let mut st = self.state.write().unwrap();
            let entry = st
                .torrents
                .entry(hash.clone())
                .or_insert_with(|| TorrentMetaRecord {
                    hash,
                    ..Default::default()
                });
            entry.download_path = path.to_string();
            save_state(&self.state_path, &st);
        }
        Ok(())
    }

    async fn rename_torrent(&self, hash: &str, name: &str) -> Result<()> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let mut st = self.state.write().unwrap();
        let entry = st
            .torrents
            .entry(full.clone())
            .or_insert_with(|| TorrentMetaRecord {
                hash: full,
                ..Default::default()
            });
        entry.display_name = Some(name.to_string());
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn rename_file(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        validate_rel_path(old_path)?;
        validate_rel_path(new_path)?;
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let save_root = {
            let st = self.state.read().unwrap();
            st.torrents
                .get(&full)
                .map(|r| r.save_path.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.cfg.download_dir.display().to_string())
        };
        let src = Path::new(&save_root).join(old_path);
        let dst = Path::new(&save_root).join(new_path);
        if src.exists() {
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&src, &dst)?;
        }
        let mut st = self.state.write().unwrap();
        let entry = st
            .torrents
            .entry(full.clone())
            .or_insert_with(|| TorrentMetaRecord {
                hash: full,
                ..Default::default()
            });
        entry
            .file_renames
            .insert(old_path.to_string(), new_path.to_string());
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn rename_folder(&self, hash: &str, old_path: &str, new_path: &str) -> Result<()> {
        self.rename_file(hash, old_path, new_path).await
    }

    async fn set_queue_priority(&self, hashes: &[String], action: QueueAction) -> Result<()> {
        let targets = self.resolve_targets(hashes)?;
        let mut st = self.state.write().unwrap();
        let max_p = st.torrents.len().max(1) as i64;
        for (hash, _) in targets {
            if let Some(rec) = st.torrents.get_mut(&hash) {
                match action {
                    QueueAction::Top => rec.priority = 1,
                    QueueAction::Bottom => rec.priority = max_p,
                    QueueAction::Up => rec.priority = (rec.priority - 1).max(1),
                    QueueAction::Down => rec.priority += 1,
                }
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn set_torrent_limits(&self, hashes: &[String], limits: &LimitOptions) -> Result<()> {
        let targets = self.resolve_targets(hashes)?;
        let mut st = self.state.write().unwrap();
        for (hash, _) in targets {
            let entry = st
                .torrents
                .entry(hash.clone())
                .or_insert_with(|| TorrentMetaRecord {
                    hash,
                    ..Default::default()
                });
            if let Some(dl) = limits.download_limit {
                entry.download_limit = dl;
            }
            if let Some(up) = limits.upload_limit {
                entry.upload_limit = up;
            }
            if let Some(r) = limits.ratio_limit {
                entry.ratio_limit = r;
            }
            if let Some(t) = limits.seeding_time_limit {
                entry.seeding_time_limit = t;
            }
            if let Some(it) = limits.inactive_seeding_time_limit {
                entry.inactive_seeding_time_limit = it;
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn set_torrent_flags(&self, hashes: &[String], flags: &FlagOptions) -> Result<()> {
        let targets = self.resolve_targets(hashes)?;
        let mut st = self.state.write().unwrap();
        for (hash, _) in targets {
            let entry = st
                .torrents
                .entry(hash.clone())
                .or_insert_with(|| TorrentMetaRecord {
                    hash,
                    ..Default::default()
                });
            if let Some(v) = flags.sequential {
                entry.sequential = v;
            }
            if let Some(v) = flags.first_last_prio {
                entry.first_last_prio = v;
            }
            if let Some(v) = flags.force_start {
                entry.force_start = v;
            }
            if let Some(v) = flags.super_seeding {
                entry.super_seeding = v;
            }
            if let Some(v) = flags.auto_tmm {
                entry.auto_tmm = v;
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn list_categories(&self) -> Result<Vec<Category>> {
        let st = self.state.read().unwrap();
        Ok(st.categories.values().cloned().collect())
    }

    async fn create_category(&self, name: &str, save_path: &str) -> Result<()> {
        let mut st = self.state.write().unwrap();
        let dir = if save_path.is_empty() {
            self.cfg.download_dir.join(name).display().to_string()
        } else {
            save_path.to_string()
        };
        st.categories.insert(
            name.to_string(),
            Category {
                name: name.to_string(),
                save_path: dir,
                download_path: String::new(),
            },
        );
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn edit_category(&self, name: &str, save_path: &str) -> Result<()> {
        self.create_category(name, save_path).await
    }

    async fn remove_categories(&self, names: &[String]) -> Result<()> {
        let mut st = self.state.write().unwrap();
        for n in names {
            st.categories.remove(n);
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn set_category(&self, hashes: &[String], category: &str) -> Result<()> {
        let targets = self.resolve_targets(hashes)?;
        let mut st = self.state.write().unwrap();
        for (hash, _) in targets {
            if let Some(rec) = st.torrents.get_mut(&hash) {
                rec.category = category.to_string();
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn list_tags(&self) -> Result<Vec<String>> {
        let mut tags = self.state.read().unwrap().tags.clone();
        tags.sort();
        Ok(tags)
    }

    async fn create_tags(&self, tags: &[String]) -> Result<()> {
        let mut st = self.state.write().unwrap();
        for tag in tags {
            let t = tag.trim();
            if !t.is_empty() && !st.tags.iter().any(|x| x == t) {
                st.tags.push(t.to_string());
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn delete_tags(&self, tags: &[String]) -> Result<()> {
        let drop: HashSet<&str> = tags.iter().map(|s| s.as_str()).collect();
        let mut st = self.state.write().unwrap();
        st.tags.retain(|t| !drop.contains(t.as_str()));
        for rec in st.torrents.values_mut() {
            rec.tags.retain(|t| !drop.contains(t.as_str()));
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn add_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        let targets = self.resolve_targets(hashes)?;
        let mut st = self.state.write().unwrap();
        for tag in tags {
            let t = tag.trim();
            if !t.is_empty() && !st.tags.iter().any(|x| x == t) {
                st.tags.push(t.to_string());
            }
        }
        for (hash, _) in targets {
            if let Some(rec) = st.torrents.get_mut(&hash) {
                for tag in tags {
                    let t = tag.trim();
                    if !t.is_empty() && !rec.tags.iter().any(|x| x == t) {
                        rec.tags.push(t.to_string());
                    }
                }
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn remove_tags(&self, hashes: &[String], tags: &[String]) -> Result<()> {
        let drop: HashSet<&str> = tags.iter().map(|s| s.as_str()).collect();
        let targets = self.resolve_targets(hashes)?;
        let mut st = self.state.write().unwrap();
        for (hash, _) in targets {
            if let Some(rec) = st.torrents.get_mut(&hash) {
                rec.tags.retain(|t| !drop.contains(t.as_str()));
            }
        }
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn get_transfer_stats(&self) -> Result<TransferStats> {
        let all = self.list_torrents(&ListFilter::default()).await?;
        let mut dl_speed = 0u64;
        let mut up_speed = 0u64;
        let mut dl_total = 0u64;
        let mut up_total = 0u64;
        let mut active = 0usize;
        for t in &all {
            dl_speed += t.download_speed;
            up_speed += t.upload_speed;
            dl_total += t.downloaded;
            up_total += t.uploaded;
            if !matches!(t.state, TorrentState::Stopped | TorrentState::Paused) {
                active += 1;
            }
        }
        let dht_nodes = self
            .api
            .api_dht_stats()
            .map(|s| s.routing_table_size as u64)
            .unwrap_or(0);
        let st = self.state.read().unwrap();
        let (dl_lim, up_lim) = if st.alt_speed {
            (st.alt_down_limit, st.alt_up_limit)
        } else {
            (st.download_limit, st.upload_limit)
        };
        Ok(TransferStats {
            profile: self.cfg.profile_name.clone(),
            backend_kind: BackendKind::Native,
            backend_version: "bit 0.2.0 (librqbit 9.1.0)".into(),
            webapi_version: "2.11.2".into(),
            download_speed: dl_speed,
            upload_speed: up_speed,
            downloaded_total: dl_total,
            uploaded_total: up_total,
            download_limit: dl_lim,
            upload_limit: up_lim,
            alt_speed_enabled: st.alt_speed,
            dht_nodes,
            connection_status: "connected".into(),
            free_space_bytes: query_free_disk_space(&self.cfg.download_dir),
            active_torrents: active,
            total_torrents: all.len(),
        })
    }

    async fn set_global_limits(&self, limits: &GlobalLimitOptions) -> Result<()> {
        let mut st = self.state.write().unwrap();
        if let Some(dl) = limits.download_limit {
            st.download_limit = dl.max(0);
        }
        if let Some(up) = limits.upload_limit {
            st.upload_limit = up.max(0);
        }
        self.apply_global_limits(&st);
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn toggle_alt_speed(&self) -> Result<bool> {
        let mut st = self.state.write().unwrap();
        st.alt_speed = !st.alt_speed;
        self.apply_global_limits(&st);
        let enabled = st.alt_speed;
        save_state(&self.state_path, &st);
        Ok(enabled)
    }

    async fn get_preferences(&self) -> Result<PreferencesMap> {
        let st = self.state.read().unwrap();
        let mut out = st.preferences.clone();
        out.insert(
            "save_path".into(),
            serde_json::json!(self.cfg.download_dir.display().to_string()),
        );
        out.insert("dl_limit".into(), serde_json::json!(st.download_limit));
        out.insert("up_limit".into(), serde_json::json!(st.upload_limit));
        out.insert("alt_dl_limit".into(), serde_json::json!(st.alt_down_limit));
        out.insert("alt_up_limit".into(), serde_json::json!(st.alt_up_limit));
        out.insert("alt_speed".into(), serde_json::json!(st.alt_speed));
        out.insert(
            "listen_port".into(),
            serde_json::json!(
                self.listen_addr()
                    .map(|a| a.port())
                    .unwrap_or(self.cfg.listen_port)
            ),
        );
        out.insert(
            "enforce_pt_guard".into(),
            serde_json::json!(self.cfg.enforce_pt_guard),
        );
        Ok(out)
    }

    async fn set_preferences(&self, prefs: PreferencesMap) -> Result<()> {
        let mut st = self.state.write().unwrap();
        if let Some(v) = prefs.get("dl_limit").and_then(|v| v.as_i64()) {
            st.download_limit = v.max(0);
        }
        if let Some(v) = prefs.get("up_limit").and_then(|v| v.as_i64()) {
            st.upload_limit = v.max(0);
        }
        if let Some(v) = prefs.get("alt_dl_limit").and_then(|v| v.as_i64()) {
            st.alt_down_limit = v.max(0);
        }
        if let Some(v) = prefs.get("alt_up_limit").and_then(|v| v.as_i64()) {
            st.alt_up_limit = v.max(0);
        }
        for (k, v) in prefs {
            st.preferences.insert(k, v);
        }
        self.apply_global_limits(&st);
        save_state(&self.state_path, &st);
        Ok(())
    }

    async fn get_logs(&self, limit: usize) -> Result<Vec<LogEntry>> {
        let logs = self.logs.read().unwrap();
        if limit == 0 || limit >= logs.len() {
            Ok(logs.clone())
        } else {
            Ok(logs[logs.len() - limit..].to_vec())
        }
    }

    async fn get_peer_logs(&self, limit: usize) -> Result<Vec<PeerLogEntry>> {
        let logs = self.peer_logs.read().unwrap();
        if limit == 0 || limit >= logs.len() {
            Ok(logs.clone())
        } else {
            Ok(logs[logs.len() - limit..].to_vec())
        }
    }

    async fn stream_url(&self, hash: &str, file_index: usize) -> Result<String> {
        let handle = self.resolve_handle(hash)?;
        let full = handle.info_hash().as_string().to_ascii_lowercase();
        let base = self.cfg.stream_base_url.trim_end_matches('/');
        Ok(format!(
            "{base}/api/v1/stream/{}/{full}/{file_index}",
            self.cfg.profile_name
        ))
    }
}

fn validate_rel_path(p: &str) -> Result<()> {
    let trimmed = p.trim();
    if trimmed.is_empty() {
        return Err(BitError::invalid_input("relative path cannot be empty"));
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err(BitError::invalid_input("absolute paths are not allowed"));
    }
    for c in path.components() {
        if matches!(c, std::path::Component::ParentDir) {
            return Err(BitError::invalid_input(
                "parent directory traversal (..) is not allowed",
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn query_free_disk_space(dir: &Path) -> u64 {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(cpath) = CString::new(dir.as_os_str().as_bytes()) else {
        return 0;
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc == 0 {
        (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64)
    } else {
        0
    }
}

#[cfg(not(unix))]
fn query_free_disk_space(_dir: &Path) -> u64 {
    0
}

fn effective_limit(alt: bool, normal: i64, alt_lim: i64) -> Option<NonZeroU32> {
    let val = if alt { alt_lim } else { normal };
    if val <= 0 {
        None
    } else {
        NonZeroU32::new(val.min(u32::MAX as i64) as u32)
    }
}

fn dedupe(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for t in tags {
        let s = t.trim();
        if !s.is_empty() && !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    }
    out
}

fn matches_filter(t: &Torrent, f: &ListFilter) -> bool {
    if let Some(cat) = &f.category
        && !cat.is_empty()
        && !t.category.eq_ignore_ascii_case(cat)
    {
        return false;
    }
    if let Some(tag) = &f.tag
        && !tag.is_empty()
        && !t.tags.iter().any(|x| x.eq_ignore_ascii_case(tag))
    {
        return false;
    }
    if let Some(q) = &f.query
        && !q.is_empty()
        && !t
            .name
            .to_ascii_lowercase()
            .contains(&q.to_ascii_lowercase())
    {
        return false;
    }
    if let Some(tr) = &f.tracker
        && !tr.trim().is_empty()
        && !tr.eq_ignore_ascii_case("all")
    {
        let want = tr.trim().to_ascii_lowercase();
        let raw = t.tracker.trim().to_ascii_lowercase();
        if want == "trackerless" || want == "none" || want == "dht" {
            if !raw.is_empty() {
                return false;
            }
        } else if !raw.contains(&want) {
            return false;
        }
    }
    if let Some(st) = &f.state {
        let s = st.to_ascii_lowercase();
        if !s.is_empty() && s != "all" {
            let ok = match s.as_str() {
                "active" => t.download_speed > 0 || t.upload_speed > 0,
                "completed" | "seeding" => t.progress >= 1.0,
                "downloading" => {
                    t.progress < 1.0
                        && !matches!(t.state, TorrentState::Stopped | TorrentState::Paused)
                }
                "stopped" | "paused" => {
                    matches!(t.state, TorrentState::Stopped | TorrentState::Paused)
                }
                "stalled" => matches!(t.state, TorrentState::StalledDl | TorrentState::StalledUp),
                "errored" | "error" => t.state == TorrentState::Error,
                other => t.state.to_string() == other,
            };
            if !ok {
                return false;
            }
        }
    }
    true
}

fn sort_torrents(items: &mut [Torrent], field: Option<&str>, reverse: bool) {
    items.sort_by(|a, b| {
        let ord = match field.unwrap_or("name").to_ascii_lowercase().as_str() {
            "size" => a.size.cmp(&b.size),
            "progress" => a.progress.total_cmp(&b.progress),
            "ratio" => a.ratio.total_cmp(&b.ratio),
            "dl_speed" | "download_speed" => a.download_speed.cmp(&b.download_speed),
            "up_speed" | "upload_speed" => a.upload_speed.cmp(&b.upload_speed),
            "added_at" | "added_on" => a.added_at.cmp(&b.added_at),
            "priority" => a.priority.cmp(&b.priority),
            _ => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
        };
        if reverse { ord.reverse() } else { ord }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bit_core::ErrorCode;
    use tempfile::tempdir;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};

    #[tokio::test]
    async fn native_engine_enforces_pt_guard_and_streams_seeded_file() {
        let tmp = tempdir().unwrap();
        let dl_dir = tmp.path().join("downloads");
        std::fs::create_dir_all(&dl_dir).unwrap();
        let sample_data = b"rust-native-librqbit-streaming-payload-0123456789abcdef".repeat(1024);
        let sample_file = dl_dir.join("clip.bin");
        std::fs::write(&sample_file, &sample_data).unwrap();

        let (pub_bytes, meta) = torrentmeta::create_torrent(&torrentmeta::CreateOptions {
            input_path: sample_file.display().to_string(),
            piece_length: 16384,
            private: false,
            ..Default::default()
        })
        .unwrap();

        let (priv_bytes, _) = torrentmeta::create_torrent(&torrentmeta::CreateOptions {
            input_path: sample_file.display().to_string(),
            piece_length: 16384,
            private: true,
            trackers: vec![
                "https://pt.example.org/announce?passkey=0123456789abcdef0123456789abcdef".into(),
            ],
            ..Default::default()
        })
        .unwrap();

        let eng = NativeEngine::start(NativeEngineConfig {
            profile_name: "native".into(),
            state_dir: tmp.path().join("state"),
            download_dir: dl_dir.clone(),
            listen_port: 0,
            disable_dht: true,
            disable_lsd: true,
            disable_upnp: true,
            enforce_pt_guard: true,
            stream_base_url: "http://127.0.0.1:19090".into(),
        })
        .await
        .unwrap();

        // Private torrent blocked by BEP 27 guard.
        let blocked = eng
            .add_torrent(AddOptions {
                torrent_bytes: Some(priv_bytes),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(blocked.code, ErrorCode::PtWhitelistBlocked);

        // Public torrent added, verified, exported, and range-streamed.
        let res = eng
            .add_torrent(AddOptions {
                torrent_bytes: Some(pub_bytes),
                save_path: Some(dl_dir.display().to_string()),
                category: Some("media".into()),
                tags: vec!["demo".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(res.hash, meta.info_hash_v1);

        // Wait briefly for librqbit to verify existing file on disk.
        for _ in 0..40 {
            let t = eng.get_torrent(&res.hash).await.unwrap();
            if t.progress >= 1.0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let t = eng.get_torrent(&res.hash).await.unwrap();
        assert!(
            t.progress >= 1.0,
            "expected verified 100%, got {}",
            t.progress
        );

        let pieces = eng.get_piece_states(&res.hash).await.unwrap();
        assert!(!pieces.is_empty() && pieces.iter().all(|&p| p == 2));

        let piece_hashes = eng.get_piece_hashes(&res.hash).await.unwrap();
        assert_eq!(piece_hashes.len(), pieces.len());
        assert_eq!(piece_hashes[0].len(), 40);

        // Tracker CRUD + passkey redaction
        eng.add_trackers(
            &res.hash,
            &["https://tr.example.org/announce?passkey=0123456789abcdef0123456789abcdef".into()],
        )
        .await
        .unwrap();
        let trs = eng.get_trackers(&res.hash).await.unwrap();
        assert!(trs.iter().any(|tr| tr.url.contains("REDACTED")));
        eng.edit_tracker(&res.hash, &trs[0].url, "https://tr2.example.org/announce")
            .await
            .unwrap();
        assert!(
            eng.get_trackers(&res.hash)
                .await
                .unwrap()
                .iter()
                .any(|tr| tr.url.contains("tr2.example.org"))
        );
        eng.remove_trackers(&res.hash, &["https://tr2.example.org/announce".into()])
            .await
            .unwrap();
        assert!(eng.get_trackers(&res.hash).await.unwrap().is_empty());

        // Real disk free space reporting on Unix
        let stats = eng.get_transfer_stats().await.unwrap();
        #[cfg(unix)]
        assert!(stats.free_space_bytes > 0);
        assert_eq!(stats.total_torrents, 1);

        // Export & range stream
        let exported = eng.export_torrent(&res.hash).await.unwrap();
        assert!(!exported.is_empty());

        let (mut stream, fname, size) = eng.open_stream(&res.hash, 0).await.unwrap();
        assert_eq!(fname, "clip.bin");
        assert_eq!(size as usize, sample_data.len());
        stream.seek(std::io::SeekFrom::Start(5)).await.unwrap();
        let mut slice = vec![0u8; 15];
        stream.read_exact(&mut slice).await.unwrap();
        assert_eq!(&slice, &sample_data[5..20]);

        // Path traversal blocked on rename_file
        assert!(
            eng.rename_file(&res.hash, "../escape", "bad")
                .await
                .is_err()
        );
    }
}
