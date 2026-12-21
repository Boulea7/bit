use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    Native,
    Qbittorrent,
    Transmission,
    Deluge,
    Rtorrent,
    Biglybt,
    Rqbit,
    Aria2,
}

impl BackendKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Qbittorrent => "qbittorrent",
            Self::Transmission => "transmission",
            Self::Deluge => "deluge",
            Self::Rtorrent => "rtorrent",
            Self::Biglybt => "biglybt",
            Self::Rqbit => "rqbit",
            Self::Aria2 => "aria2",
        }
    }

    pub fn is_pt_whitelisted_default(&self) -> bool {
        matches!(
            self,
            Self::Qbittorrent | Self::Transmission | Self::Deluge | Self::Rtorrent
        )
    }
}

impl std::fmt::Display for BackendKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorrentState {
    Downloading,
    Seeding,
    Stopped,
    Paused,
    Checking,
    QueuedDl,
    QueuedUp,
    StalledDl,
    StalledUp,
    Metadata,
    Moving,
    Error,
    Unknown,
}

impl std::fmt::Display for TorrentState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Downloading => "downloading",
            Self::Seeding => "seeding",
            Self::Stopped => "stopped",
            Self::Paused => "paused",
            Self::Checking => "checking",
            Self::QueuedDl => "queued_dl",
            Self::QueuedUp => "queued_up",
            Self::StalledDl => "stalled_dl",
            Self::StalledUp => "stalled_up",
            Self::Metadata => "metadata",
            Self::Moving => "moving",
            Self::Error => "error",
            Self::Unknown => "unknown",
        };
        f.write_str(s)
    }
}

/// Aligns 1:1 with qBittorrent file priority codes (0=skip, 1=normal, 6=high, 7=max).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum FilePriority {
    Skip = 0,
    Normal = 1,
    High = 6,
    Max = 7,
}

impl FilePriority {
    pub fn from_code(code: i64) -> Self {
        match code {
            0 => Self::Skip,
            6 => Self::High,
            7 => Self::Max,
            _ => Self::Normal,
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "0" | "skip" | "none" => Self::Skip,
            "6" | "high" => Self::High,
            "7" | "max" | "maximum" => Self::Max,
            _ => Self::Normal,
        }
    }

    pub fn code(&self) -> u8 {
        *self as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueAction {
    Top,
    Up,
    Down,
    Bottom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Torrent {
    #[serde(default)]
    pub profile: String,
    pub backend_kind: BackendKind,
    pub hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_v2: Option<String>,
    pub name: String,
    pub state: TorrentState,
    #[serde(default)]
    pub raw_state: String,
    pub progress: f64,
    pub size: u64,
    #[serde(default)]
    pub total_size: u64,
    #[serde(default)]
    pub downloaded: u64,
    #[serde(default)]
    pub uploaded: u64,
    #[serde(default)]
    pub downloaded_session: u64,
    #[serde(default)]
    pub uploaded_session: u64,
    #[serde(default)]
    pub amount_left: u64,
    #[serde(default)]
    pub download_speed: u64,
    #[serde(default)]
    pub upload_speed: u64,
    #[serde(default)]
    pub ratio: f64,
    #[serde(default)]
    pub eta: i64,
    #[serde(default)]
    pub num_seeds: i64,
    #[serde(default)]
    pub num_leeches: i64,
    #[serde(default)]
    pub total_seeds: i64,
    #[serde(default)]
    pub total_leeches: i64,
    #[serde(default)]
    pub availability: f64,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub save_path: String,
    #[serde(default)]
    pub download_path: String,
    #[serde(default)]
    pub content_path: String,
    #[serde(default)]
    pub tracker: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub sequential: bool,
    #[serde(default)]
    pub first_last_prio: bool,
    #[serde(default)]
    pub force_start: bool,
    #[serde(default)]
    pub super_seeding: bool,
    #[serde(default)]
    pub auto_tmm: bool,
    #[serde(default)]
    pub download_limit: i64,
    #[serde(default)]
    pub upload_limit: i64,
    #[serde(default)]
    pub ratio_limit: f64,
    #[serde(default)]
    pub seeding_time_limit: i64,
    #[serde(default)]
    pub inactive_seeding_time_limit: i64,
    #[serde(default)]
    pub seeding_time: i64,
    #[serde(default)]
    pub time_active: i64,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub completed_at: i64,
    #[serde(default)]
    pub last_activity: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub magnet_uri: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl Torrent {
    pub fn compact(&self) -> TorrentCompact {
        TorrentCompact {
            profile: self.profile.clone(),
            hash: self.hash.clone(),
            name: self.name.clone(),
            state: self.state,
            progress_pct: (self.progress * 10000.0).round() / 100.0,
            size: self.size,
            dl_speed: self.download_speed,
            up_speed: self.upload_speed,
            ratio: (self.ratio * 1000.0).round() / 1000.0,
            eta: self.eta,
            category: self.category.clone(),
            tags: self.tags.clone(),
            private: self.private,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentCompact {
    pub profile: String,
    pub hash: String,
    pub name: String,
    pub state: TorrentState,
    pub progress_pct: f64,
    pub size: u64,
    pub dl_speed: u64,
    pub up_speed: u64,
    pub ratio: f64,
    pub eta: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub private: bool,
}

/// Detailed generic properties aligned with qBittorrent `/api/v2/torrents/properties`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TorrentProperties {
    pub hash: String,
    pub save_path: String,
    pub creation_date: i64,
    pub piece_size: u64,
    pub pieces_have: u64,
    pub pieces_num: u64,
    pub comment: String,
    pub created_by: String,
    pub total_wasted: u64,
    pub total_uploaded: u64,
    pub total_downloaded: u64,
    pub up_limit: i64,
    pub dl_limit: i64,
    pub time_elapsed: i64,
    pub seeding_time: i64,
    pub nb_connections: i64,
    pub nb_connections_limit: i64,
    pub share_ratio: f64,
    pub addition_date: i64,
    pub completion_date: i64,
    pub is_private: bool,
    pub reannounce: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentFile {
    pub index: usize,
    pub path: String,
    pub size: u64,
    pub progress: f64,
    pub priority: FilePriority,
    #[serde(default)]
    pub availability: f64,
    #[serde(default)]
    pub is_seed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tracker {
    pub url: String,
    pub status: String,
    pub tier: i32,
    #[serde(default)]
    pub num_peers: i64,
    #[serde(default)]
    pub num_seeds: i64,
    #[serde(default)]
    pub num_leeches: i64,
    #[serde(default)]
    pub num_downloaded: i64,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Peer {
    pub address: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub download_speed: u64,
    #[serde(default)]
    pub upload_speed: u64,
    #[serde(default)]
    pub downloaded: u64,
    #[serde(default)]
    pub uploaded: u64,
    #[serde(default)]
    pub flags: String,
    #[serde(default)]
    pub connection: String,
    #[serde(default)]
    pub relevance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSeed {
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferStats {
    pub profile: String,
    pub backend_kind: BackendKind,
    #[serde(default)]
    pub backend_version: String,
    #[serde(default)]
    pub webapi_version: String,
    #[serde(default)]
    pub download_speed: u64,
    #[serde(default)]
    pub upload_speed: u64,
    #[serde(default)]
    pub downloaded_total: u64,
    #[serde(default)]
    pub uploaded_total: u64,
    #[serde(default)]
    pub download_limit: i64,
    #[serde(default)]
    pub upload_limit: i64,
    #[serde(default)]
    pub alt_speed_enabled: bool,
    #[serde(default)]
    pub dht_nodes: u64,
    #[serde(default)]
    pub connection_status: String,
    #[serde(default)]
    pub free_space_bytes: u64,
    #[serde(default)]
    pub active_torrents: usize,
    #[serde(default)]
    pub total_torrents: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildInfo {
    pub version: String,
    pub webapi_version: String,
    pub libtorrent: String,
    pub engine: String,
    pub bitness: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub name: String,
    #[serde(default)]
    pub save_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub download_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListFilter {
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub tracker: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub hashes: Vec<String>,
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddOptions {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(skip)]
    pub torrent_bytes: Option<Vec<u8>>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub save_path: Option<String>,
    #[serde(default)]
    pub download_path: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub sequential: bool,
    #[serde(default)]
    pub first_last_piece_prio: bool,
    #[serde(default)]
    pub skip_checking: bool,
    #[serde(default)]
    pub auto_tmm: Option<bool>,
    #[serde(default)]
    pub content_layout: Option<String>,
    #[serde(default)]
    pub download_limit: Option<i64>,
    #[serde(default)]
    pub upload_limit: Option<i64>,
    #[serde(default)]
    pub ratio_limit: Option<f64>,
    #[serde(default)]
    pub seeding_time_limit: Option<i64>,
    #[serde(default)]
    pub preallocate: Option<bool>,
    #[serde(default)]
    pub rename: Option<String>,
    #[serde(default)]
    pub cookie: Option<String>,
    #[serde(default)]
    pub allow_private_native: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddResult {
    pub profile: String,
    pub backend_kind: BackendKind,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub routed_by: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LimitOptions {
    pub download_limit: Option<i64>,
    pub upload_limit: Option<i64>,
    pub ratio_limit: Option<f64>,
    pub seeding_time_limit: Option<i64>,
    pub inactive_seeding_time_limit: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlagOptions {
    pub sequential: Option<bool>,
    pub first_last_prio: Option<bool>,
    pub force_start: Option<bool>,
    pub super_seeding: Option<bool>,
    pub auto_tmm: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlobalLimitOptions {
    pub download_limit: Option<i64>,
    pub upload_limit: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Capabilities {
    pub pt_whitelisted: bool,
    pub native_streaming: bool,
    pub file_priority: bool,
    pub sequential: bool,
    pub first_last_prio: bool,
    pub force_start: bool,
    pub super_seeding: bool,
    pub categories: bool,
    pub tags: bool,
    pub auto_tmm: bool,
    pub queue_priority: bool,
    pub per_torrent_limits: bool,
    pub share_limits: bool,
    pub global_limits: bool,
    pub alt_speed: bool,
    pub tracker_management: bool,
    pub peers_inspect: bool,
    pub add_peers: bool,
    pub ban_peers: bool,
    pub piece_states: bool,
    pub piece_hashes: bool,
    pub webseeds: bool,
    pub move_location: bool,
    pub rename: bool,
    pub rename_file_folder: bool,
    pub export_torrent: bool,
    pub recheck: bool,
    pub reannounce: bool,
    pub preferences: bool,
    pub logs: bool,
    pub rss: bool,
    pub search_plugins: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: i64,
    pub timestamp: i64,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerLogEntry {
    pub id: i64,
    pub ip: String,
    pub timestamp: i64,
    pub blocked: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchPlugin {
    pub name: String,
    pub full_name: String,
    pub enabled: bool,
    pub url: String,
    pub version: String,
    #[serde(default)]
    pub supported_categories: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReleaseInfo {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clean_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u16>,
    #[serde(default)]
    pub complete: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resolution: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub video_codec: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hdr: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub channels: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editions: Vec<String>,
    #[serde(default)]
    pub is_bdmv: bool,
    #[serde(default)]
    pub is_bdiso: bool,
    #[serde(default)]
    pub is_remux: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_result_id: Option<String>,
    pub title: String,
    pub indexer: String,
    pub source_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub info_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub magnet_uri: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub download_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub details_url: String,
    pub size: u64,
    pub seeders: u64,
    pub leechers: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub freeleech: bool,
    #[serde(default)]
    pub download_factor: f64,
    #[serde(default)]
    pub upload_factor: f64,
    #[serde(default)]
    pub private: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<ReleaseInfo>,
    #[serde(default)]
    pub score: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub score_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssFeed {
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssItem {
    pub feed: String,
    pub id: String,
    pub title: String,
    pub link: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub torrent_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub magnet_uri: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default)]
    pub is_read: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssRule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub feeds: Vec<String>,
    #[serde(default)]
    pub must_contain: String,
    #[serde(default)]
    pub must_not_contain: String,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub episode_filter: String,
    #[serde(default)]
    pub smart_filter: bool,
    #[serde(default)]
    pub min_size_bytes: u64,
    #[serde(default)]
    pub max_size_bytes: u64,
    #[serde(default)]
    pub freeleech_only: bool,
    #[serde(default)]
    pub assigned_category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub save_path: String,
    #[serde(default)]
    pub target_profile: String,
    #[serde(default)]
    pub add_paused: bool,
    #[serde(default)]
    pub ignore_days: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaFile {
    pub path: String,
    pub length: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TorrentMeta {
    pub format: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub info_hash_v1: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub info_hash_v2: String,
    pub name: String,
    pub private: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub announce: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub announce_list: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub url_list: Vec<String>,
    pub piece_length: u64,
    pub piece_count: usize,
    pub total_size: u64,
    #[serde(default)]
    pub files: Vec<MetaFile>,
    pub file_count: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created_by: String,
    #[serde(default)]
    pub creation_date: i64,
    pub is_bdmv: bool,
    pub is_bdiso: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub magnet_uri: String,
    pub contains_passkey: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditIssue {
    pub severity: String,
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub target: String,
    pub passed: bool,
    pub pt_ready: bool,
    pub bd_compliant: bool,
    pub recommended_piece_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<TorrentMeta>,
    pub issues: Vec<AuditIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossSeedCandidate {
    pub source_profile: String,
    pub source_hash: String,
    pub name: String,
    pub size: u64,
    pub save_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content_path: String,
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<String>,
    pub recommended_step: String,
}

pub type PreferencesMap = HashMap<String, serde_json::Value>;

fn default_true() -> bool {
    true
}
