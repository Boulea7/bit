use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{BackendKind, BitError, Result, RssFeed, RssRule};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileConfig {
    pub kind: BackendKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default, skip_serializing)]
    pub password: String,
    #[serde(default, skip_serializing)]
    pub token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pt_whitelisted: Option<bool>,
    #[serde(default)]
    pub timeout_sec: u64,
    #[serde(default)]
    pub insecure_tls: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl ProfileConfig {
    pub fn is_pt_whitelisted(&self) -> bool {
        self.pt_whitelisted
            .unwrap_or_else(|| self.kind.is_pt_whitelisted_default())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingRule {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracker_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_bdmv: Option<bool>,
    #[serde(default)]
    pub min_size_bytes: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    pub target_profile: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub assign_category: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assign_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preallocate: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexerConfig {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String, // torznab, prowlarr, torrentcsv, bitmagnet, nyaa
    pub url: String,
    #[serde(default, skip_serializing)]
    pub api_key: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub private: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonConfig {
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    #[serde(default)]
    pub state_dir: String,
    #[serde(default)]
    pub download_dir: String,
    #[serde(default = "default_torrent_port")]
    pub torrent_port: u16,
    #[serde(default = "default_rss_poll")]
    pub rss_poll_minutes: u64,
    #[serde(default, skip_serializing)]
    pub auth_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyConfig {
    #[serde(default = "default_true")]
    pub enforce_pt_guard: bool,
    #[serde(default = "default_true")]
    pub redact_passkeys: bool,
    #[serde(default = "default_true")]
    pub require_delete_confirm: bool,
    #[serde(default = "default_protected_tags")]
    pub protected_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchFolderConfig {
    pub name: String,
    pub dir: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target_profile: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default = "default_true")]
    pub delete_after_add: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Time-of-day/day-of-week Alt-Speed (Turtle Mode) scheduler aligned with Transmission & qBittorrent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BandwidthSchedule {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_sched_start")]
    pub start_hour: u8,
    #[serde(default)]
    pub start_minute: u8,
    #[serde(default = "default_sched_end")]
    pub end_hour: u8,
    #[serde(default)]
    pub end_minute: u8,
    /// 0=Sun, 1=Mon, ..., 6=Sat. Empty means every day.
    #[serde(default)]
    pub days: Vec<u8>,
    #[serde(default)]
    pub alt_download_limit: i64,
    #[serde(default)]
    pub alt_upload_limit: i64,
}

/// ruTorrent-inspired reusable Ratio Groups with automated post-seed actions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatioGroup {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub min_ratio: f64,
    #[serde(default)]
    pub max_ratio: f64,
    #[serde(default)]
    pub min_seeding_minutes: i64,
    #[serde(default)]
    pub max_seeding_minutes: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracker_domains: Vec<String>,
    /// pause | remove | tag:<name>
    #[serde(default = "default_ratio_action")]
    pub action: String,
}

/// Deluge Execute / qBittorrent External Program / Transmission script-torrent-done + Agent Webhook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventHook {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// on_added | on_completed | on_error
    pub event: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub webhook_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
}

/// Transmission / qBittorrent / BiglyBT IP filter blocklist configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlocklistConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file_path: String,
    #[serde(default = "default_blocklist_hours")]
    pub auto_update_hours: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_profile_name")]
    pub default_profile: String,
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileConfig>,
    #[serde(default)]
    pub routing_rules: Vec<RoutingRule>,
    #[serde(default)]
    pub indexers: Vec<IndexerConfig>,
    #[serde(default)]
    pub rss_feeds: Vec<RssFeed>,
    #[serde(default)]
    pub rss_rules: Vec<RssRule>,
    #[serde(default)]
    pub watch_folders: Vec<WatchFolderConfig>,
    #[serde(default)]
    pub bandwidth_schedule: BandwidthSchedule,
    #[serde(default)]
    pub ratio_groups: Vec<RatioGroup>,
    #[serde(default)]
    pub hooks: Vec<EventHook>,
    #[serde(default)]
    pub blocklist: BlocklistConfig,
    #[serde(default = "default_daemon")]
    pub daemon: DaemonConfig,
    #[serde(default = "default_safety")]
    pub safety: SafetyConfig,
}

impl Default for Config {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let state_dir = home.join(".local/share/bit").display().to_string();
        let download_dir = home.join("Downloads/bit").display().to_string();
        let mut profiles = BTreeMap::new();
        profiles.insert(
            "native".to_string(),
            ProfileConfig {
                kind: BackendKind::Native,
                url: "http://127.0.0.1:19090".to_string(),
                username: String::new(),
                password: String::new(),
                token: String::new(),
                save_path: download_dir.clone(),
                data_dir: state_dir.clone(),
                pt_whitelisted: Some(false),
                timeout_sec: 20,
                insecure_tls: false,
                description:
                    "Built-in pure-Rust BitTorrent engine (librqbit); private trackers auto-blocked"
                        .to_string(),
            },
        );
        Self {
            default_profile: "native".to_string(),
            profiles,
            routing_rules: Vec::new(),
            indexers: vec![
                IndexerConfig {
                    name: "torrentcsv".to_string(),
                    kind: "torrentcsv".to_string(),
                    url: "https://torrents-csv.com/service/search".to_string(),
                    api_key: String::new(),
                    enabled: true,
                    private: false,
                },
                IndexerConfig {
                    name: "nyaa".to_string(),
                    kind: "nyaa".to_string(),
                    url: "https://nyaa.si/".to_string(),
                    api_key: String::new(),
                    enabled: true,
                    private: false,
                },
            ],
            rss_feeds: Vec::new(),
            rss_rules: Vec::new(),
            watch_folders: Vec::new(),
            bandwidth_schedule: BandwidthSchedule::default(),
            ratio_groups: Vec::new(),
            hooks: Vec::new(),
            blocklist: BlocklistConfig::default(),
            daemon: DaemonConfig {
                listen_addr: default_listen_addr(),
                state_dir,
                download_dir,
                torrent_port: default_torrent_port(),
                rss_poll_minutes: default_rss_poll(),
                auth_token: String::new(),
            },
            safety: default_safety(),
        }
    }
}

impl Config {
    pub fn default_path() -> PathBuf {
        if let Ok(env) = std::env::var("BIT_CONFIG")
            && !env.trim().is_empty()
        {
            return PathBuf::from(env.trim());
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/bit/config.yaml")
    }

    pub fn load(path: Option<&Path>) -> Result<Self> {
        let p = path.map(PathBuf::from).unwrap_or_else(Self::default_path);
        if !p.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&p)?;
        let re = Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap();
        let expanded = re.replace_all(&raw, |caps: &regex::Captures| {
            std::env::var(&caps[1]).unwrap_or_default()
        });
        let mut cfg: Config = serde_yaml_ng::from_str(&expanded)
            .map_err(|e| BitError::invalid_input(format!("parse config {}: {e}", p.display())))?;
        if cfg.profiles.is_empty() {
            cfg.profiles = Self::default().profiles;
        }
        if cfg.default_profile.is_empty() || !cfg.profiles.contains_key(&cfg.default_profile) {
            if cfg.profiles.contains_key("native") {
                cfg.default_profile = "native".to_string();
            } else if let Some(first) = cfg.profiles.keys().next() {
                cfg.default_profile = first.clone();
            }
        }
        cfg.expand_tilde_paths();
        Ok(cfg)
    }

    pub fn save(&self, path: Option<&Path>) -> Result<PathBuf> {
        let p = path.map(PathBuf::from).unwrap_or_else(Self::default_path);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let yaml = serde_yaml_ng::to_string(self)
            .map_err(|e| BitError::invalid_input(format!("serialize config: {e}")))?;
        fs::write(&p, yaml)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
        }
        Ok(p)
    }

    pub fn whitelisted_profile_names(&self) -> Vec<String> {
        let order = [
            BackendKind::Qbittorrent,
            BackendKind::Transmission,
            BackendKind::Deluge,
            BackendKind::Rtorrent,
        ];
        let mut out = Vec::new();
        for kind in order {
            for (name, prof) in &self.profiles {
                if prof.kind == kind && prof.is_pt_whitelisted() && !out.contains(name) {
                    out.push(name.clone());
                }
            }
        }
        for (name, prof) in &self.profiles {
            if prof.is_pt_whitelisted() && !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

    fn expand_tilde_paths(&mut self) {
        let Some(home) = dirs::home_dir() else {
            return;
        };
        let expand = |p: &str| -> String {
            if p == "~" {
                home.display().to_string()
            } else if let Some(rest) = p.strip_prefix("~/") {
                home.join(rest).display().to_string()
            } else {
                p.to_string()
            }
        };
        self.daemon.state_dir = expand(&self.daemon.state_dir);
        self.daemon.download_dir = expand(&self.daemon.download_dir);
        for prof in self.profiles.values_mut() {
            prof.save_path = expand(&prof.save_path);
            prof.data_dir = expand(&prof.data_dir);
        }
        for rule in &mut self.routing_rules {
            rule.save_path = expand(&rule.save_path);
        }
        for wf in &mut self.watch_folders {
            wf.dir = expand(&wf.dir);
            wf.save_path = expand(&wf.save_path);
        }
        self.blocklist.file_path = expand(&self.blocklist.file_path);
    }
}

fn default_sched_start() -> u8 {
    9
}
fn default_sched_end() -> u8 {
    23
}
fn default_ratio_action() -> String {
    "pause".to_string()
}
fn default_blocklist_hours() -> u64 {
    24
}

fn default_true() -> bool {
    true
}
fn default_profile_name() -> String {
    "native".to_string()
}
fn default_listen_addr() -> String {
    "127.0.0.1:19090".to_string()
}
fn default_torrent_port() -> u16 {
    42069
}
fn default_rss_poll() -> u64 {
    15
}
fn default_protected_tags() -> Vec<String> {
    vec!["hr".into(), "keep".into(), "pt-perm".into()]
}
fn default_daemon() -> DaemonConfig {
    Config::default().daemon
}
fn default_safety() -> SafetyConfig {
    SafetyConfig {
        enforce_pt_guard: true,
        redact_passkeys: true,
        require_delete_confirm: true,
        protected_tags: default_protected_tags(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn loads_yaml_and_orders_whitelisted_profiles() {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("config.yaml");
        fs::write(
            &path,
            r#"
default_profile: native
profiles:
  native:
    kind: native
    save_path: ~/Downloads/bit
  nas-tr:
    kind: transmission
    url: http://127.0.0.1:9091/transmission/rpc
  pt-qb:
    kind: qbittorrent
    url: http://127.0.0.1:8080
    username: admin
"#,
        )
        .unwrap();
        let cfg = Config::load(Some(&path)).unwrap();
        assert_eq!(cfg.whitelisted_profile_names(), vec!["pt-qb", "nas-tr"]);
        assert!(!cfg.profiles["native"].is_pt_whitelisted());
    }
}
