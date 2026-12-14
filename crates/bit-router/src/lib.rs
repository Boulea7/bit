use bit_adapters::{
    aria2::{Aria2Client, Aria2Options},
    bit_remote::BitRemoteClient,
    deluge::{DelugeClient, DelugeOptions},
    qbittorrent::{QbOptions, QbittorrentClient},
    rqbit::{RqbitClient, RqbitOptions},
    rtorrent::{RtorrentClient, RtorrentOptions},
    transmission::{TransmissionClient, TransmissionOptions},
};
use bit_core::config::{Config, DaemonConfig, ProfileConfig, RoutingRule};
use bit_core::ptguard;
use bit_core::redact::redact_string;
use bit_core::torrentmeta;
use bit_core::{
    AddOptions, AddResult, Backend, BackendKind, BitError, Capabilities, CrossSeedCandidate,
    ListFilter, Result, Torrent, TorrentMeta, TransferStats,
};
use bit_discover::search::SearchCache;
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileHealth {
    pub name: String,
    pub kind: BackendKind,
    pub default: bool,
    pub pt_whitelisted: bool,
    pub reachable: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    pub capabilities: Capabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<TransferStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletePreview {
    pub profile: String,
    pub delete_files: bool,
    pub targets: Vec<Torrent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Multi-backend orchestrator coordinating profiles, smart PT/BD routing, guardrails, and search cache.
pub struct RouterManager {
    cfg: RwLock<Config>,
    config_path: RwLock<Option<std::path::PathBuf>>,
    backends: RwLock<HashMap<String, Arc<dyn Backend>>>,
    search_cache: SearchCache,
}

impl RouterManager {
    pub fn new(cfg: Config) -> Self {
        Self {
            cfg: RwLock::new(cfg),
            config_path: RwLock::new(None),
            backends: RwLock::new(HashMap::new()),
            search_cache: SearchCache::default(),
        }
    }

    pub fn with_config_path(self, path: Option<std::path::PathBuf>) -> Self {
        *self.config_path.write().unwrap() = path;
        self
    }

    pub fn config(&self) -> Config {
        self.cfg.read().unwrap().clone()
    }

    pub fn update_config(&self, cfg: Config) {
        *self.cfg.write().unwrap() = cfg;
    }

    /// Applies an in-place config mutation, drops stale external backend clients so new credentials/URLs take effect,
    /// and persists the updated YAML configuration to disk.
    pub fn mutate_and_save_config<F>(&self, mutate: F) -> Result<Config>
    where
        F: FnOnce(&mut Config) -> Result<()>,
    {
        let next = {
            let mut guard = self.cfg.write().unwrap();
            let mut copy = guard.clone();
            mutate(&mut copy)?;
            *guard = copy.clone();
            copy
        };
        // Invalidate cached external adapters while keeping any directly registered in-process native engine.
        {
            let mut pool = self.backends.write().unwrap();
            pool.retain(|name, b| {
                next.profiles.contains_key(name) && b.kind() == BackendKind::Native
            });
        }
        let path = self.config_path.read().unwrap().clone();
        next.save(path.as_deref())?;
        Ok(next)
    }

    pub fn search_cache(&self) -> &SearchCache {
        &self.search_cache
    }

    pub fn register_backend(&self, name: impl Into<String>, backend: Arc<dyn Backend>) {
        self.backends.write().unwrap().insert(name.into(), backend);
    }

    pub fn profile_names(&self) -> Vec<String> {
        self.cfg.read().unwrap().profiles.keys().cloned().collect()
    }

    pub fn resolve_profile(&self, requested: Option<&str>) -> String {
        if let Some(p) = requested {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        self.cfg.read().unwrap().default_profile.clone()
    }

    pub fn backend(&self, requested: Option<&str>) -> Result<Arc<dyn Backend>> {
        let name = self.resolve_profile(requested);
        if let Some(existing) = self.backends.read().unwrap().get(&name) {
            return Ok(existing.clone());
        }
        let (prof, dcfg) = {
            let cfg = self.cfg.read().unwrap();
            let prof = cfg
                .profiles
                .get(&name)
                .cloned()
                .ok_or_else(|| BitError::not_found("profile", &name))?;
            (prof, cfg.daemon.clone())
        };
        let built = build_backend(&name, &prof, &dcfg)?;
        self.backends.write().unwrap().insert(name, built.clone());
        Ok(built)
    }

    pub async fn add_torrent_smart(
        &self,
        requested_profile: Option<&str>,
        mut opts: AddOptions,
    ) -> Result<AddResult> {
        let meta = inspect_add_options(&mut opts);
        let cfg = self.config();

        let mut target_profile = requested_profile
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let mut routed_by = "explicit".to_string();
        let mut matched_rule: Option<RoutingRule> = None;

        if target_profile.is_none() {
            if let Some(rule) = match_routing_rule(&cfg, meta.as_ref(), &opts) {
                target_profile = Some(rule.target_profile.clone());
                routed_by = format!("rule:{}", rule.name);
                matched_rule = Some(rule);
            } else if meta
                .as_ref()
                .map(|m| m.private || m.contains_passkey)
                .unwrap_or(false)
            {
                let wl = cfg.whitelisted_profile_names();
                if let Some(first) = wl.first() {
                    target_profile = Some(first.clone());
                    routed_by = "auto-pt-whitelist".to_string();
                } else {
                    target_profile = Some(cfg.default_profile.clone());
                    routed_by = "default".to_string();
                }
            } else {
                target_profile = Some(cfg.default_profile.clone());
                routed_by = "default".to_string();
            }
        }

        let profile_name = target_profile.unwrap_or_else(|| cfg.default_profile.clone());
        let decision = ptguard::evaluate_add(
            &cfg,
            &profile_name,
            meta.as_ref(),
            opts.allow_private_native,
        )?;

        if let Some(rule) = &matched_rule {
            if opts.save_path.as_deref().unwrap_or("").is_empty() && !rule.save_path.is_empty() {
                opts.save_path = Some(rule.save_path.clone());
            }
            if opts.category.as_deref().unwrap_or("").is_empty() && !rule.assign_category.is_empty()
            {
                opts.category = Some(rule.assign_category.clone());
            }
            if !rule.assign_tags.is_empty() {
                opts.tags.extend(rule.assign_tags.iter().cloned());
            }
            if opts.preallocate.is_none() {
                opts.preallocate = rule.preallocate;
            }
        }
        if opts.save_path.as_deref().unwrap_or("").is_empty()
            && let Some(prof) = cfg.profiles.get(&profile_name)
            && !prof.save_path.is_empty()
        {
            opts.save_path = Some(prof.save_path.clone());
        }

        let backend = self.backend(Some(&profile_name))?;
        let mut res = backend.add_torrent(opts).await?;
        if res.hash.is_empty()
            && let Some(m) = &meta
        {
            res.hash = m.info_hash_v1.clone();
        }
        if res.name.is_empty()
            && let Some(m) = &meta
        {
            res.name = m.name.clone();
        }
        res.profile = profile_name;
        res.backend_kind = backend.kind();
        res.routed_by = routed_by;
        if let Some(m) = &meta {
            res.private = m.private || m.contains_passkey;
        }
        res.warnings.extend(decision.warnings);
        Ok(res)
    }

    pub async fn list_torrents(
        &self,
        profile: Option<&str>,
        filter: &ListFilter,
    ) -> Result<(Vec<Torrent>, HashMap<String, String>)> {
        let want_all = profile
            .map(|p| p.eq_ignore_ascii_case("all"))
            .unwrap_or(false);
        if !want_all {
            let b = self.backend(profile)?;
            let items = b.list_torrents(filter).await?;
            return Ok((items, HashMap::new()));
        }

        let names = self.profile_names();
        let futs = names.into_iter().map(|name| {
            let f = filter.clone();
            async move {
                let res = match self.backend(Some(&name)) {
                    Ok(b) => b.list_torrents(&f).await,
                    Err(e) => Err(e),
                };
                (name, res)
            }
        });

        let mut merged = Vec::new();
        let mut errs = HashMap::new();
        for (name, res) in join_all(futs).await {
            match res {
                Ok(items) => merged.extend(items),
                Err(e) => {
                    errs.insert(name, redact_string(&e.message));
                }
            }
        }
        if let Some(sort_key) = filter.sort.as_deref()
            && !sort_key.is_empty()
        {
            merged.sort_by(|a, b| {
                let ord = match sort_key.to_ascii_lowercase().as_str() {
                    "size" => a.size.cmp(&b.size),
                    "progress" => a
                        .progress
                        .partial_cmp(&b.progress)
                        .unwrap_or(std::cmp::Ordering::Equal),
                    "dl_speed" | "dlspeed" | "download_speed" => {
                        a.download_speed.cmp(&b.download_speed)
                    }
                    "up_speed" | "upspeed" | "upload_speed" => a.upload_speed.cmp(&b.upload_speed),
                    "ratio" => a
                        .ratio
                        .partial_cmp(&b.ratio)
                        .unwrap_or(std::cmp::Ordering::Equal),
                    "eta" => a.eta.cmp(&b.eta),
                    "added_at" | "added_on" => a.added_at.cmp(&b.added_at),
                    "priority" => a.priority.cmp(&b.priority),
                    _ => a
                        .name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase()),
                };
                if filter.reverse { ord.reverse() } else { ord }
            });
        }
        if let Some(off) = filter.offset
            && off > 0
        {
            if off >= merged.len() {
                merged.clear();
            } else {
                merged = merged.split_off(off);
            }
        }
        if let Some(lim) = filter.limit
            && lim > 0
            && merged.len() > lim
        {
            merged.truncate(lim);
        }
        Ok((merged, errs))
    }

    pub async fn doctor(&self) -> Vec<ProfileHealth> {
        let cfg = self.config();
        let names = self.profile_names();
        let futs = names.into_iter().map(|name| {
            let prof = cfg.profiles.get(&name).cloned();
            let is_def = cfg.default_profile == name;
            async move {
                let Some(prof) = prof else {
                    return ProfileHealth {
                        name,
                        kind: BackendKind::Native,
                        default: is_def,
                        pt_whitelisted: false,
                        reachable: false,
                        version: String::new(),
                        error: "profile missing".into(),
                        capabilities: Capabilities::default(),
                        stats: None,
                    };
                };
                let mut h = ProfileHealth {
                    name: name.clone(),
                    kind: prof.kind,
                    default: is_def,
                    pt_whitelisted: prof.is_pt_whitelisted(),
                    reachable: false,
                    version: String::new(),
                    error: String::new(),
                    capabilities: Capabilities::default(),
                    stats: None,
                };
                match self.backend(Some(&name)) {
                    Err(e) => h.error = redact_string(&e.message),
                    Ok(b) => {
                        h.capabilities = b.capabilities();
                        match b.ping().await {
                            Ok(st) => {
                                h.reachable = true;
                                h.version = st.backend_version.clone();
                                h.stats = Some(st);
                            }
                            Err(e) => h.error = redact_string(&e.message),
                        }
                    }
                }
                h
            }
        });
        join_all(futs).await
    }

    pub async fn preview_delete(
        &self,
        profile: Option<&str>,
        hashes: &[String],
        delete_files: bool,
    ) -> Result<DeletePreview> {
        let prof_name = self.resolve_profile(profile);
        let b = self.backend(Some(&prof_name))?;
        let targets = b
            .list_torrents(&ListFilter {
                hashes: hashes.to_vec(),
                ..Default::default()
            })
            .await?;
        let protected_tags = self.config().safety.protected_tags;

        let mut preview = DeletePreview {
            profile: prof_name,
            delete_files,
            targets: targets.clone(),
            protected: Vec::new(),
            warnings: Vec::new(),
        };
        for t in &targets {
            for tag in &t.tags {
                if protected_tags.iter().any(|p| p.eq_ignore_ascii_case(tag)) {
                    preview.protected.push(format!(
                        "{} ({}: tag \"{}\")",
                        t.name,
                        &t.hash[..t.hash.len().min(8)],
                        tag
                    ));
                }
            }
            if t.private && t.ratio < 1.0 && t.seeding_time < 72 * 3600 {
                preview.warnings.push(format!(
                    "private torrent \"{}\" has ratio {:.2} and seeding time {}h; early removal may trigger H&R",
                    t.name,
                    t.ratio,
                    t.seeding_time / 3600
                ));
            }
        }
        Ok(preview)
    }

    pub async fn plan_cross_seed(&self, profile: Option<&str>) -> Result<Vec<CrossSeedCandidate>> {
        let (items, _) = self
            .list_torrents(profile.or(Some("all")), &ListFilter::default())
            .await?;
        Ok(items
            .into_iter()
            .map(|t| {
                let mut blockers = Vec::new();
                if t.progress < 1.0 {
                    blockers.push(format!(
                        "incomplete ({:.1}%); never hardlink cross-seed incomplete torrents due to piece-boundary corruption risk",
                        t.progress * 100.0
                    ));
                }
                if t.save_path.is_empty() {
                    blockers.push("save_path unavailable from backend".into());
                }
                let ready = blockers.is_empty();
                CrossSeedCandidate {
                    source_profile: t.profile,
                    source_hash: t.hash,
                    name: t.name,
                    size: t.size,
                    save_path: t.save_path,
                    content_path: t.content_path,
                    ready,
                    blockers,
                    recommended_step: if ready {
                        "1) hardlink content into target tracker folder on same filesystem; 2) add target .torrent with --paused; 3) run `bit recheck` to 100% before starting".into()
                    } else {
                        "wait for 100% completion and recheck before cross-seeding".into()
                    },
                }
            })
            .collect())
    }
}

fn match_routing_rule(
    cfg: &Config,
    meta: Option<&TorrentMeta>,
    opts: &AddOptions,
) -> Option<RoutingRule> {
    for r in &cfg.routing_rules {
        if let Some(want_priv) = r.private {
            let is_priv = meta
                .map(|m| m.private || m.contains_passkey)
                .unwrap_or(false);
            if is_priv != want_priv {
                continue;
            }
        }
        if let Some(want_bd) = r.is_bdmv {
            let is_bd = meta.map(|m| m.is_bdmv || m.is_bdiso).unwrap_or(false);
            if is_bd != want_bd {
                continue;
            }
        }
        if r.min_size_bytes > 0 {
            let sz = meta.map(|m| m.total_size).unwrap_or(0);
            if sz < r.min_size_bytes {
                continue;
            }
        }
        if !r.category.is_empty()
            && !opts
                .category
                .as_deref()
                .unwrap_or("")
                .eq_ignore_ascii_case(&r.category)
        {
            continue;
        }
        if !r.tracker_domains.is_empty() && !meta_matches_domains(meta, &r.tracker_domains) {
            continue;
        }
        return Some(r.clone());
    }
    None
}

fn meta_matches_domains(meta: Option<&TorrentMeta>, domains: &[String]) -> bool {
    let Some(m) = meta else { return false };
    let mut urls = Vec::new();
    if !m.announce.is_empty() {
        urls.push(m.announce.as_str());
    }
    for tier in &m.announce_list {
        for tr in tier {
            urls.push(tr.as_str());
        }
    }
    for raw in urls {
        if let Ok(u) = Url::parse(raw)
            && let Some(host) = u.host_str()
        {
            let h = host.to_ascii_lowercase();
            if domains.iter().any(|d| {
                let dl = d.trim().to_ascii_lowercase();
                h == dl || h.ends_with(&format!(".{dl}"))
            }) {
                return true;
            }
        }
    }
    false
}

fn inspect_add_options(opts: &mut AddOptions) -> Option<TorrentMeta> {
    if let Some(b) = &opts.torrent_bytes
        && !b.is_empty()
    {
        return torrentmeta::inspect_bytes(b).ok();
    }
    let src = opts.source.as_deref()?.trim();
    if src.is_empty() {
        return None;
    }
    if src.to_ascii_lowercase().starts_with("magnet:?") {
        return torrentmeta::parse_magnet(src).ok();
    }
    if Path::new(src).exists()
        && let Ok(raw) = std::fs::read(src)
    {
        let m = torrentmeta::inspect_bytes(&raw).ok();
        opts.torrent_bytes = Some(raw);
        return m;
    }
    None
}

fn build_backend(
    name: &str,
    prof: &ProfileConfig,
    dcfg: &DaemonConfig,
) -> Result<Arc<dyn Backend>> {
    match prof.kind {
        BackendKind::Native => {
            let url = if prof.url.is_empty() {
                format!("http://{}", dcfg.listen_addr)
            } else {
                prof.url.clone()
            };
            let token = if prof.token.is_empty() {
                dcfg.auth_token.clone()
            } else {
                prof.token.clone()
            };
            Ok(Arc::new(BitRemoteClient::new(
                name.to_string(),
                url,
                token,
                prof.timeout_sec,
            )?))
        }
        BackendKind::Qbittorrent => Ok(Arc::new(QbittorrentClient::new(QbOptions {
            profile: name.to_string(),
            base_url: prof.url.clone(),
            username: prof.username.clone(),
            password: prof.password.clone(),
            bearer_token: prof.token.clone(),
            timeout_sec: prof.timeout_sec,
            insecure_tls: prof.insecure_tls,
        })?)),
        BackendKind::Transmission => Ok(Arc::new(TransmissionClient::new(TransmissionOptions {
            profile: name.to_string(),
            base_url: prof.url.clone(),
            username: prof.username.clone(),
            password: prof.password.clone(),
            timeout_sec: prof.timeout_sec,
            insecure_tls: prof.insecure_tls,
        })?)),
        BackendKind::Deluge => Ok(Arc::new(DelugeClient::new(DelugeOptions {
            profile: name.to_string(),
            base_url: prof.url.clone(),
            password: prof.password.clone(),
            timeout_sec: prof.timeout_sec,
            insecure_tls: prof.insecure_tls,
        })?)),
        BackendKind::Rtorrent => Ok(Arc::new(RtorrentClient::new(RtorrentOptions {
            profile: name.to_string(),
            base_url: prof.url.clone(),
            username: prof.username.clone(),
            password: prof.password.clone(),
            timeout_sec: prof.timeout_sec,
            insecure_tls: prof.insecure_tls,
        })?)),
        BackendKind::Rqbit => Ok(Arc::new(RqbitClient::new(RqbitOptions {
            profile: name.to_string(),
            base_url: prof.url.clone(),
            username: prof.username.clone(),
            password: prof.password.clone(),
            timeout_sec: prof.timeout_sec,
            insecure_tls: prof.insecure_tls,
        })?)),
        BackendKind::Aria2 => Ok(Arc::new(Aria2Client::new(Aria2Options {
            profile: name.to_string(),
            base_url: prof.url.clone(),
            secret: prof.token.clone(),
            timeout_sec: prof.timeout_sec,
            insecure_tls: prof.insecure_tls,
        })?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use bit_core::{FilePriority, TorrentFile, TorrentState, Tracker};
    use tempfile::tempdir;

    struct StubBackend {
        name: String,
        kind: BackendKind,
        torrents: Vec<Torrent>,
    }

    #[async_trait]
    impl Backend for StubBackend {
        fn name(&self) -> &str {
            &self.name
        }
        fn kind(&self) -> BackendKind {
            self.kind
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                pt_whitelisted: self.kind.is_pt_whitelisted_default(),
                ..Default::default()
            }
        }
        async fn list_torrents(&self, filter: &ListFilter) -> Result<Vec<Torrent>> {
            if filter.hashes.is_empty() {
                return Ok(self.torrents.clone());
            }
            Ok(self
                .torrents
                .iter()
                .filter(|t| filter.hashes.iter().any(|h| t.hash.starts_with(h)))
                .cloned()
                .collect())
        }
        async fn get_torrent(&self, hash: &str) -> Result<Torrent> {
            self.torrents
                .iter()
                .find(|t| t.hash.starts_with(hash))
                .cloned()
                .ok_or_else(|| BitError::not_found("torrent", hash))
        }
        async fn add_torrent(&self, _opts: AddOptions) -> Result<AddResult> {
            Ok(AddResult {
                profile: self.name.clone(),
                backend_kind: self.kind,
                hash: "1111222233334444555566667777888899990000".into(),
                name: "stub".into(),
                private: false,
                routed_by: String::new(),
                warnings: Vec::new(),
            })
        }
        async fn start_torrents(&self, _: &[String]) -> Result<()> {
            Ok(())
        }
        async fn stop_torrents(&self, _: &[String]) -> Result<()> {
            Ok(())
        }
        async fn remove_torrents(&self, _: &[String], _: bool) -> Result<()> {
            Ok(())
        }
        async fn recheck_torrents(&self, _: &[String]) -> Result<()> {
            Ok(())
        }
        async fn reannounce_torrents(&self, _: &[String]) -> Result<()> {
            Ok(())
        }
        async fn get_files(&self, _: &str) -> Result<Vec<TorrentFile>> {
            Ok(vec![])
        }
        async fn set_file_priority(&self, _: &str, _: &[usize], _: FilePriority) -> Result<()> {
            Ok(())
        }
        async fn get_trackers(&self, _: &str) -> Result<Vec<Tracker>> {
            Ok(vec![])
        }
        async fn get_transfer_stats(&self) -> Result<TransferStats> {
            Ok(TransferStats {
                profile: self.name.clone(),
                backend_kind: self.kind,
                backend_version: "stub".into(),
                webapi_version: "1".into(),
                download_speed: 0,
                upload_speed: 0,
                downloaded_total: 0,
                uploaded_total: 0,
                download_limit: 0,
                upload_limit: 0,
                alt_speed_enabled: false,
                dht_nodes: 0,
                connection_status: "connected".into(),
                free_space_bytes: 0,
                active_torrents: self.torrents.len(),
                total_torrents: self.torrents.len(),
            })
        }
    }

    fn make_torrent(
        hash: &str,
        name: &str,
        progress: f64,
        private: bool,
        tags: Vec<&str>,
    ) -> Torrent {
        Torrent {
            profile: "pt-qb".into(),
            backend_kind: BackendKind::Qbittorrent,
            hash: hash.into(),
            hash_v2: None,
            name: name.into(),
            state: if progress >= 1.0 {
                TorrentState::Seeding
            } else {
                TorrentState::Downloading
            },
            raw_state: "seeding".into(),
            progress,
            size: 1024,
            total_size: 1024,
            downloaded: (progress * 1024.0) as u64,
            uploaded: 100,
            downloaded_session: 0,
            uploaded_session: 0,
            amount_left: ((1.0 - progress) * 1024.0) as u64,
            download_speed: 0,
            upload_speed: 0,
            ratio: 0.1,
            eta: 0,
            num_seeds: 1,
            num_leeches: 0,
            total_seeds: 1,
            total_leeches: 0,
            availability: 1.0,
            priority: 1,
            category: "movies".into(),
            tags: tags.into_iter().map(String::from).collect(),
            save_path: "/media/movies".into(),
            download_path: String::new(),
            content_path: "/media/movies/item".into(),
            tracker: String::new(),
            private,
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
            seeding_time: 1800,
            time_active: 1800,
            added_at: 0,
            completed_at: 0,
            last_activity: 0,
            magnet_uri: String::new(),
            comment: String::new(),
            error: String::new(),
        }
    }

    #[tokio::test]
    async fn smart_routes_private_torrents_protects_hr_deletes_and_blocks_incomplete_cross_seed() {
        let tmp = tempdir().unwrap();
        let src = tmp.path().join("pt-movie.mkv");
        std::fs::write(&src, vec![0xAB; 32_768]).unwrap();
        let (priv_bytes, _) = torrentmeta::create_torrent(&torrentmeta::CreateOptions {
            input_path: src.display().to_string(),
            trackers: vec![
                "https://pt.example.org/announce?passkey=0123456789abcdef0123456789abcdef".into(),
            ],
            private: true,
            ..Default::default()
        })
        .unwrap();

        let mut cfg = Config::default();
        cfg.profiles.insert(
            "pt-qb".into(),
            ProfileConfig {
                kind: BackendKind::Qbittorrent,
                url: "http://127.0.0.1:8080".into(),
                username: String::new(),
                password: String::new(),
                token: String::new(),
                save_path: "/media/movies".into(),
                data_dir: String::new(),
                pt_whitelisted: Some(true),
                timeout_sec: 5,
                insecure_tls: false,
                description: String::new(),
            },
        );
        let mgr = RouterManager::new(cfg);
        mgr.register_backend(
            "native",
            Arc::new(StubBackend {
                name: "native".into(),
                kind: BackendKind::Native,
                torrents: vec![],
            }),
        );
        mgr.register_backend(
            "pt-qb",
            Arc::new(StubBackend {
                name: "pt-qb".into(),
                kind: BackendKind::Qbittorrent,
                torrents: vec![
                    make_torrent(
                        "aaaa1111aaaa1111",
                        "HR.Protected.Movie",
                        1.0,
                        true,
                        vec!["hr"],
                    ),
                    make_torrent("bbbb2222bbbb2222", "Incomplete.BDMV", 0.42, true, vec![]),
                ],
            }),
        );

        // Private torrent with no explicit profile must auto-route to pt-qb.
        let added = mgr
            .add_torrent_smart(
                None,
                AddOptions {
                    torrent_bytes: Some(priv_bytes.clone()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(added.profile, "pt-qb");
        assert_eq!(added.routed_by, "auto-pt-whitelist");

        // Explicit attempt to send private torrent to native must be blocked by PT guard.
        let err = mgr
            .add_torrent_smart(
                Some("native"),
                AddOptions {
                    torrent_bytes: Some(priv_bytes),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, bit_core::ErrorCode::PtWhitelistBlocked);

        // Delete preview detects protected tag and H&R risk.
        let preview = mgr
            .preview_delete(Some("pt-qb"), &["aaaa1111".into()], true)
            .await
            .unwrap();
        assert_eq!(preview.protected.len(), 1);
        assert_eq!(preview.warnings.len(), 1);

        // Cross-seed plan marks 100% torrent ready and blocks 42% incomplete torrent.
        let plan = mgr.plan_cross_seed(Some("pt-qb")).await.unwrap();
        assert_eq!(plan.len(), 2);
        assert!(
            plan.iter()
                .find(|c| c.source_hash.starts_with("aaaa"))
                .unwrap()
                .ready
        );
        assert!(
            !plan
                .iter()
                .find(|c| c.source_hash.starts_with("bbbb"))
                .unwrap()
                .ready
        );
    }
}
