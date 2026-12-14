use bit_core::{Category, PreferencesMap};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TorrentMetaRecord {
    pub hash: String,
    pub display_name: Option<String>,
    pub category: String,
    pub tags: Vec<String>,
    pub save_path: String,
    #[serde(default)]
    pub download_path: String,
    pub private: bool,
    pub sequential: bool,
    pub first_last_prio: bool,
    pub force_start: bool,
    pub super_seeding: bool,
    pub auto_tmm: bool,
    pub priority: i64,
    pub download_limit: i64,
    pub upload_limit: i64,
    pub ratio_limit: f64,
    pub seeding_time_limit: i64,
    #[serde(default)]
    pub inactive_seeding_time_limit: i64,
    pub added_at: i64,
    pub completed_at: i64,
    pub comment: String,
    pub extra_trackers: Vec<String>,
    #[serde(default)]
    pub removed_trackers: Vec<String>,
    #[serde(default)]
    pub edited_trackers: HashMap<String, String>,
    #[serde(default)]
    pub manual_peers: Vec<String>,
    #[serde(default)]
    pub file_renames: HashMap<String, String>,
    #[serde(default)]
    pub file_priorities: HashMap<usize, u8>,
    pub webseeds: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarState {
    #[serde(default)]
    pub torrents: HashMap<String, TorrentMetaRecord>,
    #[serde(default)]
    pub categories: BTreeMap<String, Category>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub download_limit: i64,
    #[serde(default)]
    pub upload_limit: i64,
    #[serde(default = "default_alt_down")]
    pub alt_down_limit: i64,
    #[serde(default = "default_alt_up")]
    pub alt_up_limit: i64,
    #[serde(default)]
    pub alt_speed: bool,
    #[serde(default)]
    pub banned_peers: Vec<String>,
    #[serde(default)]
    pub preferences: PreferencesMap,
}

fn default_alt_down() -> i64 {
    512 * 1024
}

fn default_alt_up() -> i64 {
    256 * 1024
}

impl Default for SidecarState {
    fn default() -> Self {
        Self {
            torrents: HashMap::new(),
            categories: BTreeMap::new(),
            tags: Vec::new(),
            download_limit: 0,
            upload_limit: 0,
            alt_down_limit: default_alt_down(),
            alt_up_limit: default_alt_up(),
            alt_speed: false,
            banned_peers: Vec::new(),
            preferences: PreferencesMap::new(),
        }
    }
}

pub fn load_state(path: &Path) -> SidecarState {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => SidecarState::default(),
    }
}

pub fn save_state(path: &Path, state: &SidecarState) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(state) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
}
