use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "bit",
    version = "0.2.0",
    about = "Agent-native BitTorrent client, 1:1 multi-backend control plane, embedded Web UI, and MCP server",
    long_about = "bit provides a minimal daily CLI, 1:1 qBittorrent/mainstream daemon control, an embedded React Web UI (`bit serve`), a native Rust BitTorrent engine (librqbit), PT/BD safety guardrails, and a spec-compliant MCP server (`bit mcp`)."
)]
pub struct Cli {
    /// Path to config YAML (overrides BIT_CONFIG and ~/.config/bit/config.yaml)
    #[arg(long, global = true, env = "BIT_CONFIG")]
    pub config: Option<PathBuf>,

    /// Target backend profile (or "all" for ls/status/cross-seed)
    #[arg(short = 'p', long, global = true, env = "BIT_PROFILE")]
    pub profile: Option<String>,

    /// Emit pretty-printed JSON output
    #[arg(long, global = true)]
    pub json: bool,

    /// Emit newline-delimited JSON (one object per line)
    #[arg(long, global = true)]
    pub jsonl: bool,

    /// Comma-separated JSON fields to project (implies JSON output)
    #[arg(long, global = true)]
    pub fields: Option<String>,

    /// Compact representation (ideal for LLM/Agent context budgets)
    #[arg(long, global = true)]
    pub compact: bool,

    /// Suppress non-essential text output
    #[arg(short = 'q', long, global = true)]
    pub quiet: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Show global transfer stats and health across configured profiles
    Status,

    /// List torrents (minimal alias: `bit ls`)
    #[command(alias = "list")]
    Ls(LsArgs),

    /// Inspect a torrent (metadata, files, trackers, peers, piece map, webseeds)
    #[command(alias = "inspect")]
    Get(GetArgs),

    /// Add a magnet URI, .torrent file, or URL with smart PT/BD routing
    Add(AddArgs),

    /// Start / resume one or more torrents
    #[command(alias = "resume")]
    Start(HashesArgs),

    /// Stop / pause one or more torrents
    #[command(alias = "pause")]
    Stop(HashesArgs),

    /// Remove torrents (previews H&R and protected tags; requires --confirm when deleting files)
    #[command(alias = "remove")]
    Rm(RmArgs),

    /// Force hash recheck on torrents
    Recheck(HashesArgs),

    /// Force tracker reannounce on torrents
    Reannounce(HashesArgs),

    /// Watch a torrent's live progress until target reached or timeout
    Watch(WatchArgs),

    /// Search configured Torznab, Prowlarr, public indexers, and qBittorrent plugins
    #[command(alias = "search")]
    Find(FindArgs),

    /// Start the full-stack daemon: native Rust engine + embedded Web UI + /api/v1 + /api/v2 (qB compat) + /mcp
    #[command(alias = "daemon")]
    Serve(ServeArgs),

    /// Run the Model Context Protocol (MCP) server over stdio or Streamable HTTP
    Mcp(McpArgs),

    /// List files inside a torrent
    Files(HashArg),

    /// Set file download priorities (0=skip, 1=normal, 6=high, 7=max)
    FilePrio(FilePrioArgs),

    /// Manage torrent trackers (list, add, edit, remove)
    Trackers(TrackersArgs),

    /// Inspect, add, or ban peers
    Peers(PeersArgs),

    /// Show piece completion map and summary (or piece hashes with --hashes)
    Pieces(PiecesArgs),

    /// List HTTP/FTP web seeds for a torrent
    Webseeds(HashArg),

    /// Export a .torrent file from a backend
    Export(ExportArgs),

    /// Print the HTTP 206 Range streaming URL for a file in the native engine
    Stream(StreamArgs),

    /// Move torrent storage location
    Move(MoveArgs),

    /// Rename a torrent display name
    Rename(RenameArgs),

    /// Rename a file inside a torrent
    RenameFile(RenamePathArgs),

    /// Rename a folder inside a torrent
    RenameFolder(RenamePathArgs),

    /// Adjust torrent queue priority (top, up, down, bottom)
    Queue(QueueArgs),

    /// Set per-torrent bandwidth, ratio, or seeding time limits
    Limit(LimitArgs),

    /// Toggle per-torrent flags (sequential, first-last, auto-tmm, super-seeding, force-start)
    Toggle(ToggleArgs),

    /// Manage categories (list, create, edit, remove, set)
    #[command(alias = "category")]
    Cat(CatArgs),

    /// Manage tags (list, create, delete, add, remove)
    Tag(TagArgs),

    /// Global speed limits and Alternative Speed toggle
    Speed(SpeedArgs),

    /// Get or update backend preferences (JSON)
    Prefs(PrefsArgs),

    /// View backend main or peer logs
    Logs(LogsArgs),

    /// Manage remote qBittorrent search plugins
    Plugins(PluginsArgs),

    /// Manage local and remote RSS feeds and auto-download rules
    Rss(RssArgs),

    /// Run automation engines (watch folders, ratio groups, IP blocklist, tuning presets)
    Auto(AutoArgs),

    /// Inspect, create, or audit .torrent files and BDMV/BD release folders
    Meta(MetaArgs),

    /// Plan safe hardlink cross-seeding across profiles
    CrossSeed(CrossSeedArgs),

    /// Show configured profiles and capability matrix
    Profiles,

    /// Run live connectivity and capability diagnostics across all profiles
    Doctor,

    /// Query the PT client whitelist & compliance database
    Whitelist(WhitelistArgs),

    /// Initialize or inspect bit configuration
    Config(ConfigArgs),

    /// Print version and build information
    Version,
}

#[derive(Debug, Args)]
pub struct LsArgs {
    /// Filter by state (downloading, seeding, paused, active, completed, stalled, error, checking)
    #[arg(long)]
    pub state: Option<String>,
    /// Filter by category
    #[arg(long)]
    pub category: Option<String>,
    /// Filter by tag
    #[arg(long)]
    pub tag: Option<String>,
    /// Filter by tracker domain (or "trackerless")
    #[arg(long)]
    pub tracker: Option<String>,
    /// Substring filter on name or hash
    #[arg(short = 'f', long)]
    pub query: Option<String>,
    /// Sort column (name, size, progress, download_speed, upload_speed, ratio, eta, added_at, priority)
    #[arg(long)]
    pub sort: Option<String>,
    /// Reverse sort order
    #[arg(long)]
    pub reverse: bool,
    /// Maximum number of torrents to return
    #[arg(long)]
    pub limit: Option<usize>,
    /// Pagination offset
    #[arg(long)]
    pub offset: Option<usize>,
}

#[derive(Debug, Args)]
pub struct GetArgs {
    /// Full or prefix torrent hash
    pub hash: String,
    /// Comma-separated extras: properties,files,trackers,peers,pieces,webseeds,all
    #[arg(long, default_value = "properties,files,trackers")]
    pub include: String,
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Magnet URI, local .torrent file path, or HTTP(S) torrent URL
    pub source: String,
    /// Destination directory
    #[arg(long)]
    pub save_path: Option<String>,
    /// Temporary incomplete download directory
    #[arg(long)]
    pub download_path: Option<String>,
    /// Category to assign
    #[arg(long)]
    pub category: Option<String>,
    /// Comma-separated tags to assign
    #[arg(long)]
    pub tags: Option<String>,
    /// Add in paused/stopped state (recommended for cross-seeding)
    #[arg(long)]
    pub paused: bool,
    /// Enable sequential piece download
    #[arg(long)]
    pub sequential: bool,
    /// Prioritize first and last pieces
    #[arg(long)]
    pub first_last: bool,
    /// Skip hash checking (dangerous unless files are already verified)
    #[arg(long)]
    pub skip_checking: bool,
    /// Automatic Torrent Management Mode
    #[arg(long)]
    pub auto_tmm: Option<bool>,
    /// Content layout (Original, Subfolder, NoSubfolder)
    #[arg(long)]
    pub content_layout: Option<String>,
    /// Per-torrent download limit in bytes/sec (0=unlimited)
    #[arg(long)]
    pub dl_limit: Option<i64>,
    /// Per-torrent upload limit in bytes/sec (0=unlimited)
    #[arg(long)]
    pub up_limit: Option<i64>,
    /// Stop seeding at this share ratio
    #[arg(long)]
    pub ratio_limit: Option<f64>,
    /// Stop seeding after this many minutes
    #[arg(long)]
    pub seeding_time_limit: Option<i64>,
    /// Custom display name
    #[arg(long)]
    pub rename: Option<String>,
    /// Override BEP 27 PT guard on native/non-whitelisted backend (self-hosted trackers only)
    #[arg(long)]
    pub allow_private_native: bool,
}

#[derive(Debug, Args)]
pub struct HashesArgs {
    /// One or more torrent hashes (or "all")
    #[arg(required = true)]
    pub hashes: Vec<String>,
}

#[derive(Debug, Args)]
pub struct HashArg {
    /// Torrent hash
    pub hash: String,
}

#[derive(Debug, Args)]
pub struct RmArgs {
    /// Torrent hashes to remove
    #[arg(required = true)]
    pub hashes: Vec<String>,
    /// Also delete downloaded files on disk
    #[arg(long)]
    pub delete_files: bool,
    /// Preview affected torrents, H&R risk, and protected tags without deleting
    #[arg(long)]
    pub dry_run: bool,
    /// Confirm destructive deletion or removal of protected-tag torrents
    #[arg(long)]
    pub confirm: bool,
}

#[derive(Debug, Args)]
pub struct WatchArgs {
    /// Torrent hash to watch
    pub hash: String,
    /// Target completion ratio (0.0 - 1.0)
    #[arg(long, default_value_t = 1.0)]
    pub target: f64,
    /// Polling interval in seconds
    #[arg(long, default_value_t = 2)]
    pub interval: u64,
    /// Optional timeout in seconds (0 = wait indefinitely)
    #[arg(long, default_value_t = 0)]
    pub timeout: u64,
}

#[derive(Debug, Args)]
pub struct FindArgs {
    /// Search query string
    pub query: String,
    /// Optional category (movies, tv, anime, music, software, all)
    #[arg(long, default_value = "")]
    pub category: String,
    /// Comma-separated indexer names to restrict search to
    #[arg(long)]
    pub indexers: Option<String>,
    /// Preferred resolution boost (e.g. 2160p, 1080p)
    #[arg(long)]
    pub prefer_resolution: Option<String>,
    /// Preferred source boost (e.g. Remux, BluRay, WEB-DL)
    #[arg(long)]
    pub prefer_source: Option<String>,
    /// Preferred codec boost (e.g. x265, AV1, x264)
    #[arg(long)]
    pub prefer_codec: Option<String>,
    /// Keep only Freeleech results
    #[arg(long)]
    pub freeleech: bool,
    /// Minimum seeder count
    #[arg(long, default_value_t = 0)]
    pub min_seeders: u64,
    /// Maximum results
    #[arg(long, default_value_t = 25)]
    pub limit: usize,
    /// Include qBittorrent remote search plugins
    #[arg(long)]
    pub include_qb: bool,
}

#[derive(Debug, Args)]
pub struct ServeArgs {
    /// HTTP bind address (Web UI + /api/v1 + /api/v2 + /mcp)
    #[arg(long)]
    pub listen: Option<String>,
    /// Native BitTorrent listening TCP port
    #[arg(long)]
    pub torrent_port: Option<u16>,
    /// Download folder for native engine
    #[arg(long)]
    pub download_dir: Option<PathBuf>,
    /// State folder for native engine persistence
    #[arg(long)]
    pub state_dir: Option<PathBuf>,
    /// Disable DHT on native engine
    #[arg(long)]
    pub disable_dht: bool,
    /// Disable Local Service Discovery on native engine
    #[arg(long)]
    pub disable_lsd: bool,
    /// Disable UPnP port forwarding on native engine
    #[arg(long)]
    pub disable_upnp: bool,
    /// Do not start the built-in native engine (control-plane + Web UI proxy mode only)
    #[arg(long)]
    pub no_native: bool,
}

#[derive(Debug, Args)]
pub struct McpArgs {
    /// Transport mode: stdio (default) or http
    #[arg(long, default_value = "stdio")]
    pub transport: String,
    /// Listen address when --transport http
    #[arg(long, default_value = "127.0.0.1:19091")]
    pub listen: String,
}

#[derive(Debug, Args)]
pub struct FilePrioArgs {
    /// Torrent hash
    pub hash: String,
    /// Comma-separated file indices (e.g. 0,1,3)
    pub indices: String,
    /// Priority: 0/skip, 1/normal, 6/high, 7/max
    pub priority: String,
}

#[derive(Debug, Args)]
pub struct TrackersArgs {
    #[command(subcommand)]
    pub action: TrackerCmd,
}

#[derive(Debug, Subcommand)]
pub enum TrackerCmd {
    List {
        hash: String,
    },
    Add {
        hash: String,
        urls: Vec<String>,
    },
    Edit {
        hash: String,
        orig_url: String,
        new_url: String,
    },
    Remove {
        hash: String,
        urls: Vec<String>,
    },
}

#[derive(Debug, Args)]
pub struct PeersArgs {
    #[command(subcommand)]
    pub action: PeerCmd,
}

#[derive(Debug, Subcommand)]
pub enum PeerCmd {
    List { hash: String },
    Add { hash: String, peers: Vec<String> },
    Ban { peers: Vec<String> },
}

#[derive(Debug, Args)]
pub struct PiecesArgs {
    /// Torrent hash
    pub hash: String,
    /// Fetch piece SHA-1 hashes instead of completion states
    #[arg(long)]
    pub hashes: bool,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    /// Torrent hash
    pub hash: String,
    /// Output .torrent path
    #[arg(short = 'o', long)]
    pub output: PathBuf,
}

#[derive(Debug, Args)]
pub struct StreamArgs {
    /// Torrent hash
    pub hash: String,
    /// Zero-based file index
    #[arg(default_value_t = 0)]
    pub file_index: usize,
}

#[derive(Debug, Args)]
pub struct MoveArgs {
    /// Target directory path
    pub location: String,
    /// Torrent hashes to relocate
    #[arg(required = true)]
    pub hashes: Vec<String>,
}

#[derive(Debug, Args)]
pub struct RenameArgs {
    /// Torrent hash
    pub hash: String,
    /// New torrent display name
    pub name: String,
}

#[derive(Debug, Args)]
pub struct RenamePathArgs {
    /// Torrent hash
    pub hash: String,
    /// Existing relative path
    pub old_path: String,
    /// New relative path
    pub new_path: String,
}

#[derive(Debug, Args)]
pub struct QueueArgs {
    /// Queue operation: top, up, down, bottom
    pub action: String,
    /// Torrent hashes
    #[arg(required = true)]
    pub hashes: Vec<String>,
}

#[derive(Debug, Args)]
pub struct LimitArgs {
    /// Torrent hashes
    #[arg(required = true)]
    pub hashes: Vec<String>,
    /// Download limit in bytes/sec (0 = unlimited)
    #[arg(long)]
    pub dl: Option<i64>,
    /// Upload limit in bytes/sec (0 = unlimited)
    #[arg(long)]
    pub up: Option<i64>,
    /// Share ratio limit (-1 = unlimited, -2 = global)
    #[arg(long)]
    pub ratio: Option<f64>,
    /// Seeding time limit in minutes (-1 = unlimited, -2 = global)
    #[arg(long)]
    pub seeding_time: Option<i64>,
    /// Inactive seeding time limit in minutes
    #[arg(long)]
    pub inactive_seeding_time: Option<i64>,
}

#[derive(Debug, Args)]
pub struct ToggleArgs {
    /// Torrent hashes
    #[arg(required = true)]
    pub hashes: Vec<String>,
    #[arg(long)]
    pub sequential: Option<bool>,
    #[arg(long)]
    pub first_last: Option<bool>,
    #[arg(long)]
    pub auto_tmm: Option<bool>,
    #[arg(long)]
    pub super_seeding: Option<bool>,
    #[arg(long)]
    pub force_start: Option<bool>,
}

#[derive(Debug, Args)]
pub struct CatArgs {
    #[command(subcommand)]
    pub action: CatCmd,
}

#[derive(Debug, Subcommand)]
pub enum CatCmd {
    List,
    Create {
        name: String,
        #[arg(default_value = "")]
        save_path: String,
    },
    Edit {
        name: String,
        save_path: String,
    },
    Remove {
        names: Vec<String>,
    },
    Set {
        category: String,
        hashes: Vec<String>,
    },
}

#[derive(Debug, Args)]
pub struct TagArgs {
    #[command(subcommand)]
    pub action: TagCmd,
}

#[derive(Debug, Subcommand)]
pub enum TagCmd {
    List,
    Create { tags: Vec<String> },
    Delete { tags: Vec<String> },
    Add { tag: String, hashes: Vec<String> },
    Remove { tag: String, hashes: Vec<String> },
}

#[derive(Debug, Args)]
pub struct SpeedArgs {
    #[command(subcommand)]
    pub action: SpeedCmd,
}

#[derive(Debug, Subcommand)]
pub enum SpeedCmd {
    /// Set global download/upload limits (bytes/sec; 0 = unlimited)
    Set {
        #[arg(long)]
        dl: Option<i64>,
        #[arg(long)]
        up: Option<i64>,
    },
    /// Toggle Alternative Speed Mode
    AltToggle,
}

#[derive(Debug, Args)]
pub struct PrefsArgs {
    #[command(subcommand)]
    pub action: PrefsCmd,
}

#[derive(Debug, Subcommand)]
pub enum PrefsCmd {
    Get,
    /// Merge JSON object into backend preferences
    Set {
        json_patch: String,
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    /// Show blocked/peer log entries instead of main daemon logs
    #[arg(long)]
    pub peers: bool,
    /// Maximum entries
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
}

#[derive(Debug, Args)]
pub struct PluginsArgs {
    #[command(subcommand)]
    pub action: PluginCmd,
}

#[derive(Debug, Subcommand)]
pub enum PluginCmd {
    List,
    Install { sources: Vec<String> },
    Uninstall { names: Vec<String> },
    Enable { names: Vec<String> },
    Disable { names: Vec<String> },
    Update,
}

#[derive(Debug, Args)]
pub struct RssArgs {
    #[command(subcommand)]
    pub action: RssCmd,
}

#[derive(Debug, Subcommand)]
pub enum RssCmd {
    /// List configured local RSS feeds and auto-download rules
    List,
    /// Evaluate local RSS rules (pass --apply to actually enqueue matches)
    Run {
        #[arg(long)]
        apply: bool,
    },
    /// List remote qBittorrent RSS feeds and auto-download rules
    RemoteList,
    /// Add a remote qBittorrent RSS feed
    RemoteAddFeed {
        url: String,
        #[arg(default_value = "")]
        path: String,
    },
    /// Remove a remote qBittorrent RSS item/feed/folder
    RemoteRemove { path: String },
    /// Remove a remote qBittorrent RSS rule
    RemoteRemoveRule { name: String },
}

#[derive(Debug, Args)]
pub struct MetaArgs {
    #[command(subcommand)]
    pub action: MetaCmd,
}

#[derive(Debug, Subcommand)]
pub enum MetaCmd {
    /// Inspect a .torrent file or magnet URI (passkeys auto-redacted)
    Inspect { target: String },
    /// Create a PT/BD-compliant .torrent file from a local file or folder
    Create {
        input: String,
        #[arg(short = 'o', long)]
        output: PathBuf,
        #[arg(short = 't', long = "tracker")]
        trackers: Vec<String>,
        #[arg(long)]
        private: bool,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        comment: Option<String>,
        #[arg(long, default_value_t = 0)]
        piece_length: u64,
        #[arg(long)]
        include_junk: bool,
    },
    /// Audit a .torrent file or release directory (BDMV/BD ISO/PT piece size/junk checks)
    Audit { target: String },
}

#[derive(Debug, Args)]
pub struct CrossSeedArgs {
    #[command(subcommand)]
    pub action: CrossSeedCmd,
}

#[derive(Debug, Subcommand)]
pub enum CrossSeedCmd {
    /// List cross-seeding candidates and hardlink safety blockers
    Plan,
}

#[derive(Debug, Args)]
pub struct WhitelistArgs {
    /// Optional client name filter (e.g. qbittorrent, transmission, deluge, aria2)
    pub query: Option<String>,
}

#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: ConfigCmd,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Write a starter ~/.config/bit/config.yaml (fails if exists unless --force)
    Init {
        #[arg(long)]
        force: bool,
    },
    /// Print resolved config path and redacted configuration
    Show,
}

#[derive(Debug, Args)]
pub struct AutoArgs {
    #[command(subcommand)]
    pub action: AutoCmd,
}

#[derive(Debug, Subcommand)]
pub enum AutoCmd {
    /// Scan configured watch folders and ingest any .torrent files
    WatchScan,
    /// Evaluate bandwidth schedule right now and sync Alt-Speed mode
    ScheduleSync,
    /// Evaluate ratio groups across profiles (pass --apply to execute actions)
    RatioRun {
        #[arg(long)]
        apply: bool,
    },
    /// Reload IP filter blocklist from configured file/URL
    BlocklistReload,
    /// Check whether an IPv4 address is matched by the loaded blocklist
    BlocklistCheck { ip: String },
    /// Apply a curated multi-client tuning preset (balanced, seedbox_racing, nas_archival, public_streaming)
    Preset { name: String },
}
