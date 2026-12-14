use async_trait::async_trait;
use std::collections::HashMap;

use crate::{
    AddOptions, AddResult, BackendKind, BitError, BuildInfo, Capabilities, Category, FilePriority,
    FlagOptions, GlobalLimitOptions, LimitOptions, ListFilter, LogEntry, Peer, PeerLogEntry,
    PreferencesMap, QueueAction, Result, RssFeed, RssRule, SearchPlugin, SearchResult, Torrent,
    TorrentFile, TorrentProperties, Tracker, TransferStats, WebSeed,
};

/// Unified 1:1 BitTorrent backend trait implemented by the native Rust engine and all six daemon adapters.
/// Operations that a particular external protocol lacks return `BitError::unsupported` cleanly.
#[async_trait]
pub trait Backend: Send + Sync {
    fn name(&self) -> &str;
    fn kind(&self) -> BackendKind;
    fn capabilities(&self) -> Capabilities;

    async fn ping(&self) -> Result<TransferStats> {
        self.get_transfer_stats().await
    }

    async fn build_info(&self) -> Result<BuildInfo> {
        let stats = self.get_transfer_stats().await?;
        Ok(BuildInfo {
            version: stats.backend_version,
            webapi_version: stats.webapi_version,
            engine: self.kind().to_string(),
            bitness: 64,
            ..Default::default()
        })
    }

    // --- Core torrent lifecycle ---
    async fn list_torrents(&self, filter: &ListFilter) -> Result<Vec<Torrent>>;
    async fn get_torrent(&self, hash: &str) -> Result<Torrent>;
    async fn get_properties(&self, hash: &str) -> Result<TorrentProperties> {
        let t = self.get_torrent(hash).await?;
        Ok(TorrentProperties {
            hash: t.hash,
            save_path: t.save_path,
            comment: t.comment,
            total_uploaded: t.uploaded,
            total_downloaded: t.downloaded,
            up_limit: t.upload_limit,
            dl_limit: t.download_limit,
            time_elapsed: t.time_active,
            seeding_time: t.seeding_time,
            share_ratio: t.ratio,
            addition_date: t.added_at,
            completion_date: t.completed_at,
            is_private: t.private,
            ..Default::default()
        })
    }
    async fn add_torrent(&self, opts: AddOptions) -> Result<AddResult>;

    async fn start_torrents(&self, hashes: &[String]) -> Result<()>;
    async fn stop_torrents(&self, hashes: &[String]) -> Result<()>;
    async fn remove_torrents(&self, hashes: &[String], delete_files: bool) -> Result<()>;
    async fn recheck_torrents(&self, hashes: &[String]) -> Result<()>;
    async fn reannounce_torrents(&self, hashes: &[String]) -> Result<()>;

    // --- Files, trackers, peers, pieces, webseeds, export ---
    async fn get_files(&self, hash: &str) -> Result<Vec<TorrentFile>>;
    async fn set_file_priority(
        &self,
        hash: &str,
        file_indices: &[usize],
        priority: FilePriority,
    ) -> Result<()>;

    async fn get_trackers(&self, hash: &str) -> Result<Vec<Tracker>>;
    async fn add_trackers(&self, _hash: &str, _urls: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "add_trackers"))
    }
    async fn edit_tracker(&self, _hash: &str, _orig_url: &str, _new_url: &str) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "edit_tracker"))
    }
    async fn remove_trackers(&self, _hash: &str, _urls: &[String]) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "remove_trackers",
        ))
    }

    async fn get_peers(&self, _hash: &str) -> Result<Vec<Peer>> {
        Err(BitError::unsupported(self.kind().as_str(), "get_peers"))
    }
    async fn add_peers(&self, _hashes: &[String], _peers: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "add_peers"))
    }
    async fn ban_peers(&self, _peers: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "ban_peers"))
    }

    async fn get_piece_states(&self, _hash: &str) -> Result<Vec<u8>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "get_piece_states",
        ))
    }
    async fn get_piece_hashes(&self, _hash: &str) -> Result<Vec<String>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "get_piece_hashes",
        ))
    }
    async fn get_webseeds(&self, _hash: &str) -> Result<Vec<WebSeed>> {
        Err(BitError::unsupported(self.kind().as_str(), "get_webseeds"))
    }
    async fn export_torrent(&self, _hash: &str) -> Result<Vec<u8>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "export_torrent",
        ))
    }

    // --- Location, rename, queue, limits, flags ---
    async fn set_location(&self, _hashes: &[String], _location: &str) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "set_location"))
    }
    async fn set_download_path(&self, _hashes: &[String], _path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_download_path",
        ))
    }
    async fn rename_torrent(&self, _hash: &str, _name: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "rename_torrent",
        ))
    }
    async fn rename_file(&self, _hash: &str, _old_path: &str, _new_path: &str) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "rename_file"))
    }
    async fn rename_folder(&self, _hash: &str, _old_path: &str, _new_path: &str) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "rename_folder"))
    }
    async fn set_queue_priority(&self, _hashes: &[String], _action: QueueAction) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_queue_priority",
        ))
    }
    async fn set_torrent_limits(&self, _hashes: &[String], _limits: &LimitOptions) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_torrent_limits",
        ))
    }
    async fn set_torrent_flags(&self, _hashes: &[String], _flags: &FlagOptions) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_torrent_flags",
        ))
    }

    // --- Categories & tags ---
    async fn list_categories(&self) -> Result<Vec<Category>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "list_categories",
        ))
    }
    async fn create_category(&self, _name: &str, _save_path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "create_category",
        ))
    }
    async fn edit_category(&self, _name: &str, _save_path: &str) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "edit_category"))
    }
    async fn remove_categories(&self, _names: &[String]) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "remove_categories",
        ))
    }
    async fn set_category(&self, _hashes: &[String], _category: &str) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "set_category"))
    }

    async fn list_tags(&self) -> Result<Vec<String>> {
        Err(BitError::unsupported(self.kind().as_str(), "list_tags"))
    }
    async fn create_tags(&self, _tags: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "create_tags"))
    }
    async fn delete_tags(&self, _tags: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "delete_tags"))
    }
    async fn add_tags(&self, _hashes: &[String], _tags: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "add_tags"))
    }
    async fn remove_tags(&self, _hashes: &[String], _tags: &[String]) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "remove_tags"))
    }

    // --- Transfer, preferences, logs, app lifecycle ---
    async fn get_transfer_stats(&self) -> Result<TransferStats>;
    async fn set_global_limits(&self, _limits: &GlobalLimitOptions) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_global_limits",
        ))
    }
    async fn toggle_alt_speed(&self) -> Result<bool> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "toggle_alt_speed",
        ))
    }
    async fn get_preferences(&self) -> Result<PreferencesMap> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "get_preferences",
        ))
    }
    async fn set_preferences(&self, _prefs: PreferencesMap) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_preferences",
        ))
    }
    async fn get_logs(&self, _limit: usize) -> Result<Vec<LogEntry>> {
        Err(BitError::unsupported(self.kind().as_str(), "get_logs"))
    }
    async fn get_peer_logs(&self, _limit: usize) -> Result<Vec<PeerLogEntry>> {
        Err(BitError::unsupported(self.kind().as_str(), "get_peer_logs"))
    }
    async fn shutdown_app(&self) -> Result<()> {
        Err(BitError::unsupported(self.kind().as_str(), "shutdown_app"))
    }

    // --- Remote RSS (1:1 qBittorrent /api/v2/rss/*) ---
    async fn list_remote_rss_feeds(&self) -> Result<Vec<RssFeed>> {
        Err(BitError::unsupported(self.kind().as_str(), "remote_rss"))
    }
    async fn add_remote_rss_folder(&self, _path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "add_remote_rss_folder",
        ))
    }
    async fn add_remote_rss_feed(&self, _url: &str, _path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "add_remote_rss_feed",
        ))
    }
    async fn remove_remote_rss_item(&self, _path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "remove_remote_rss_item",
        ))
    }
    async fn move_remote_rss_item(&self, _item_path: &str, _dest_path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "move_remote_rss_item",
        ))
    }
    async fn refresh_remote_rss_item(&self, _path: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "refresh_remote_rss_item",
        ))
    }
    async fn mark_remote_rss_read(
        &self,
        _item_path: &str,
        _article_id: Option<&str>,
    ) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "mark_remote_rss_read",
        ))
    }
    async fn list_remote_rss_rules(&self) -> Result<Vec<RssRule>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "list_remote_rss_rules",
        ))
    }
    async fn set_remote_rss_rule(&self, _rule: &RssRule) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "set_remote_rss_rule",
        ))
    }
    async fn rename_remote_rss_rule(&self, _old_name: &str, _new_name: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "rename_remote_rss_rule",
        ))
    }
    async fn remove_remote_rss_rule(&self, _name: &str) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "remove_remote_rss_rule",
        ))
    }
    async fn matching_remote_rss_articles(
        &self,
        _rule_name: &str,
    ) -> Result<HashMap<String, Vec<String>>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "matching_remote_rss_articles",
        ))
    }

    // --- Remote Search Plugins (1:1 qBittorrent /api/v2/search/*) ---
    async fn search_remote(
        &self,
        _query: &str,
        _category: &str,
        _limit: usize,
    ) -> Result<Vec<SearchResult>> {
        Err(BitError::unsupported(self.kind().as_str(), "search_remote"))
    }
    async fn list_search_plugins(&self) -> Result<Vec<SearchPlugin>> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "list_search_plugins",
        ))
    }
    async fn install_search_plugins(&self, _sources: &[String]) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "install_search_plugins",
        ))
    }
    async fn uninstall_search_plugins(&self, _names: &[String]) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "uninstall_search_plugins",
        ))
    }
    async fn enable_search_plugins(&self, _names: &[String], _enable: bool) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "enable_search_plugins",
        ))
    }
    async fn update_search_plugins(&self) -> Result<()> {
        Err(BitError::unsupported(
            self.kind().as_str(),
            "update_search_plugins",
        ))
    }

    // --- Native HTTP Range Streaming ---
    async fn stream_url(&self, _hash: &str, _file_index: usize) -> Result<String> {
        Err(BitError::unsupported(self.kind().as_str(), "stream_url"))
    }
}
