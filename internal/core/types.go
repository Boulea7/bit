package core

import "time"

// BackendKind identifies the underlying BitTorrent client implementation.
type BackendKind string

const (
	BackendNative       BackendKind = "native"
	BackendQBittorrent  BackendKind = "qbittorrent"
	BackendTransmission BackendKind = "transmission"
	BackendDeluge       BackendKind = "deluge"
	BackendRTorrent     BackendKind = "rtorrent"
	BackendRqbit        BackendKind = "rqbit"
	BackendAria2        BackendKind = "aria2"
)

// IsPTWhitelistedKind reports whether the backend type is broadly accepted on strict private trackers.
func (k BackendKind) IsPTWhitelistedKind() bool {
	switch k {
	case BackendQBittorrent, BackendTransmission, BackendDeluge, BackendRTorrent:
		return true
	default:
		return false
	}
}

// TorrentState normalizes client-specific torrent states into a single vocabulary.
type TorrentState string

const (
	StateDownloading TorrentState = "downloading"
	StateSeeding     TorrentState = "seeding"
	StateStopped     TorrentState = "stopped"
	StatePaused      TorrentState = "paused"
	StateChecking    TorrentState = "checking"
	StateQueuedDL    TorrentState = "queued_dl"
	StateQueuedUP    TorrentState = "queued_up"
	StateStalledDL   TorrentState = "stalled_dl"
	StateStalledUP   TorrentState = "stalled_up"
	StateMetadata    TorrentState = "metadata"
	StateMoving      TorrentState = "moving"
	StateError       TorrentState = "error"
	StateUnknown     TorrentState = "unknown"
)

// FilePriority aligns with qBittorrent's file priority scale (0 skip, 1 normal, 6 high, 7 max).
type FilePriority int

const (
	PrioritySkip   FilePriority = 0
	PriorityNormal FilePriority = 1
	PriorityHigh   FilePriority = 6
	PriorityMax    FilePriority = 7
)

// QueueAction represents torrent queue reordering operations.
type QueueAction string

const (
	QueueTop    QueueAction = "top"
	QueueUp     QueueAction = "up"
	QueueDown   QueueAction = "down"
	QueueBottom QueueAction = "bottom"
)

// Torrent is the canonical representation of a torrent task across all backends.
type Torrent struct {
	Profile          string       `json:"profile,omitempty"`
	BackendKind      BackendKind  `json:"backend_kind,omitempty"`
	Hash             string       `json:"hash"`
	HashV2           string       `json:"hash_v2,omitempty"`
	Name             string       `json:"name"`
	State            TorrentState `json:"state"`
	RawState         string       `json:"raw_state,omitempty"`
	Progress         float64      `json:"progress"`
	Size             int64        `json:"size"`
	TotalSize        int64        `json:"total_size,omitempty"`
	Downloaded       int64        `json:"downloaded"`
	Uploaded         int64        `json:"uploaded"`
	DownloadSpeed    int64        `json:"download_speed"`
	UploadSpeed      int64        `json:"upload_speed"`
	Ratio            float64      `json:"ratio"`
	ETA              int64        `json:"eta"`
	NumSeeds         int          `json:"num_seeds"`
	NumLeeches       int          `json:"num_leeches"`
	TotalSeeds       int          `json:"total_seeds,omitempty"`
	TotalLeeches     int          `json:"total_leeches,omitempty"`
	Availability     float64      `json:"availability,omitempty"`
	Priority         int          `json:"priority"`
	Category         string       `json:"category,omitempty"`
	Tags             []string     `json:"tags,omitempty"`
	SavePath         string       `json:"save_path,omitempty"`
	ContentPath      string       `json:"content_path,omitempty"`
	Tracker          string       `json:"tracker,omitempty"`
	Private          bool         `json:"private"`
	Sequential       bool         `json:"sequential"`
	FirstLastPrio    bool         `json:"first_last_prio"`
	ForceStart       bool         `json:"force_start"`
	SuperSeeding     bool         `json:"super_seeding"`
	AutoTMM          bool         `json:"auto_tmm"`
	DownloadLimit    int64        `json:"download_limit"`
	UploadLimit      int64        `json:"upload_limit"`
	RatioLimit       float64      `json:"ratio_limit,omitempty"`
	SeedingTimeLimit int64        `json:"seeding_time_limit,omitempty"`
	SeedingTime      int64        `json:"seeding_time,omitempty"`
	AddedAt          int64        `json:"added_at,omitempty"`
	CompletedAt      int64        `json:"completed_at,omitempty"`
	MagnetURI        string       `json:"magnet_uri,omitempty"`
	Comment          string       `json:"comment,omitempty"`
	Error            string       `json:"error,omitempty"`
}

// TorrentCompact provides a token-efficient summary designed for LLM agent listings.
type TorrentCompact struct {
	Profile       string       `json:"profile,omitempty"`
	Hash          string       `json:"hash"`
	Name          string       `json:"name"`
	State         TorrentState `json:"state"`
	ProgressPct   float64      `json:"progress_pct"`
	Size          int64        `json:"size"`
	DownloadSpeed int64        `json:"dl_speed"`
	UploadSpeed   int64        `json:"up_speed"`
	Ratio         float64      `json:"ratio"`
	ETA           int64        `json:"eta"`
	Category      string       `json:"category,omitempty"`
	Tags          []string     `json:"tags,omitempty"`
	Private       bool         `json:"private,omitempty"`
}

// Compact converts a full Torrent into a token-efficient summary.
func (t Torrent) Compact() TorrentCompact {
	return TorrentCompact{
		Profile:       t.Profile,
		Hash:          t.Hash,
		Name:          t.Name,
		State:         t.State,
		ProgressPct:   round2(t.Progress * 100),
		Size:          t.Size,
		DownloadSpeed: t.DownloadSpeed,
		UploadSpeed:   t.UploadSpeed,
		Ratio:         round3(t.Ratio),
		ETA:           t.ETA,
		Category:      t.Category,
		Tags:          t.Tags,
		Private:       t.Private,
	}
}

func round2(v float64) float64 {
	return float64(int64(v*100+0.5)) / 100
}

func round3(v float64) float64 {
	return float64(int64(v*1000+0.5)) / 1000
}

// TorrentFile describes one file within a torrent payload.
type TorrentFile struct {
	Index        int          `json:"index"`
	Path         string       `json:"path"`
	Size         int64        `json:"size"`
	Progress     float64      `json:"progress"`
	Priority     FilePriority `json:"priority"`
	Availability float64      `json:"availability,omitempty"`
	IsSeed       bool         `json:"is_seed,omitempty"`
}

// Tracker describes a single tracker entry on a torrent.
type Tracker struct {
	URL           string `json:"url"`
	Status        string `json:"status"`
	Tier          int    `json:"tier"`
	NumPeers      int    `json:"num_peers"`
	NumSeeds      int    `json:"num_seeds"`
	NumLeeches    int    `json:"num_leeches"`
	NumDownloaded int    `json:"num_downloaded,omitempty"`
	Message       string `json:"message,omitempty"`
}

// Peer describes a currently connected swarm peer.
type Peer struct {
	Address       string  `json:"address"`
	Port          int     `json:"port,omitempty"`
	Client        string  `json:"client,omitempty"`
	Country       string  `json:"country,omitempty"`
	Progress      float64 `json:"progress"`
	DownloadSpeed int64   `json:"download_speed"`
	UploadSpeed   int64   `json:"upload_speed"`
	Downloaded    int64   `json:"downloaded,omitempty"`
	Uploaded      int64   `json:"uploaded,omitempty"`
	Flags         string  `json:"flags,omitempty"`
	Connection    string  `json:"connection,omitempty"`
}

// TransferStats summarizes global client throughput and connectivity.
type TransferStats struct {
	Profile          string      `json:"profile,omitempty"`
	BackendKind      BackendKind `json:"backend_kind,omitempty"`
	BackendVersion   string      `json:"backend_version,omitempty"`
	DownloadSpeed    int64       `json:"download_speed"`
	UploadSpeed      int64       `json:"upload_speed"`
	DownloadedTotal  int64       `json:"downloaded_total"`
	UploadedTotal    int64       `json:"uploaded_total"`
	DownloadLimit    int64       `json:"download_limit"`
	UploadLimit      int64       `json:"upload_limit"`
	AltSpeedEnabled  bool        `json:"alt_speed_enabled"`
	DHTNodes         int         `json:"dht_nodes,omitempty"`
	ConnectionStatus string      `json:"connection_status,omitempty"`
	FreeSpaceBytes   int64       `json:"free_space_bytes,omitempty"`
	ActiveTorrents   int         `json:"active_torrents,omitempty"`
	TotalTorrents    int         `json:"total_torrents,omitempty"`
}

// Category represents a torrent category and its associated save directory.
type Category struct {
	Name     string `json:"name"`
	SavePath string `json:"save_path"`
}

// ListFilter filters and paginates torrent listings.
type ListFilter struct {
	State    string   `json:"state,omitempty"`
	Category string   `json:"category,omitempty"`
	Tag      string   `json:"tag,omitempty"`
	Query    string   `json:"query,omitempty"`
	Hashes   []string `json:"hashes,omitempty"`
	Sort     string   `json:"sort,omitempty"`
	Reverse  bool     `json:"reverse,omitempty"`
	Limit    int      `json:"limit,omitempty"`
	Offset   int      `json:"offset,omitempty"`
}

// AddOptions configures how a torrent is added to a backend.
type AddOptions struct {
	// Source is a magnet URI, HTTP(S) URL, or local .torrent path.
	Source string `json:"source,omitempty"`
	// TorrentBytes carries raw .torrent file contents when already loaded.
	TorrentBytes []byte `json:"-"`
	// Filename is the original .torrent filename when TorrentBytes is supplied.
	Filename string `json:"filename,omitempty"`

	SavePath           string   `json:"save_path,omitempty"`
	Category           string   `json:"category,omitempty"`
	Tags               []string `json:"tags,omitempty"`
	Paused             bool     `json:"paused,omitempty"`
	Sequential         bool     `json:"sequential,omitempty"`
	FirstLastPiecePrio bool     `json:"first_last_piece_prio,omitempty"`
	SkipChecking       bool     `json:"skip_checking,omitempty"`
	AutoTMM            *bool    `json:"auto_tmm,omitempty"`
	ContentLayout      string   `json:"content_layout,omitempty"`
	DownloadLimit      int64    `json:"download_limit,omitempty"`
	UploadLimit        int64    `json:"upload_limit,omitempty"`
	RatioLimit         float64  `json:"ratio_limit,omitempty"`
	SeedingTimeLimit   int64    `json:"seeding_time_limit,omitempty"`
	Preallocate        *bool    `json:"preallocate,omitempty"`
	Rename             string   `json:"rename,omitempty"`
	AllowPrivateNative bool     `json:"allow_private_native,omitempty"`
}

// AddResult captures the result of adding a torrent.
type AddResult struct {
	Profile     string      `json:"profile"`
	BackendKind BackendKind `json:"backend_kind"`
	Hash        string      `json:"hash,omitempty"`
	Name        string      `json:"name,omitempty"`
	Private     bool        `json:"private"`
	RoutedBy    string      `json:"routed_by,omitempty"`
	Warnings    []string    `json:"warnings,omitempty"`
}

// LimitOptions updates per-torrent bandwidth and share limits. Nil pointers leave values unchanged.
type LimitOptions struct {
	DownloadLimit    *int64   `json:"download_limit,omitempty"`
	UploadLimit      *int64   `json:"upload_limit,omitempty"`
	RatioLimit       *float64 `json:"ratio_limit,omitempty"`
	SeedingTimeLimit *int64   `json:"seeding_time_limit,omitempty"`
}

// FlagOptions toggles per-torrent behavior flags. Nil pointers leave values unchanged.
type FlagOptions struct {
	Sequential    *bool `json:"sequential,omitempty"`
	FirstLastPrio *bool `json:"first_last_prio,omitempty"`
	ForceStart    *bool `json:"force_start,omitempty"`
	SuperSeeding  *bool `json:"super_seeding,omitempty"`
	AutoTMM       *bool `json:"auto_tmm,omitempty"`
}

// GlobalLimitOptions configures client-wide speed limits.
type GlobalLimitOptions struct {
	DownloadLimit *int64 `json:"download_limit,omitempty"`
	UploadLimit   *int64 `json:"upload_limit,omitempty"`
}

// LogEntry represents an application log line from a backend.
type LogEntry struct {
	ID        int64  `json:"id"`
	Timestamp int64  `json:"timestamp"`
	Level     string `json:"level"`
	Message   string `json:"message"`
}

// Capabilities declares which operations a backend supports natively.
type Capabilities struct {
	PTWhitelisted     bool `json:"pt_whitelisted"`
	NativeStreaming   bool `json:"native_streaming"`
	FilePriority      bool `json:"file_priority"`
	Sequential        bool `json:"sequential"`
	FirstLastPrio     bool `json:"first_last_prio"`
	ForceStart        bool `json:"force_start"`
	SuperSeeding      bool `json:"super_seeding"`
	Categories        bool `json:"categories"`
	Tags              bool `json:"tags"`
	AutoTMM           bool `json:"auto_tmm"`
	QueuePriority     bool `json:"queue_priority"`
	PerTorrentLimits  bool `json:"per_torrent_limits"`
	ShareLimits       bool `json:"share_limits"`
	GlobalLimits      bool `json:"global_limits"`
	AltSpeed          bool `json:"alt_speed"`
	TrackerManagement bool `json:"tracker_management"`
	PeersInspect      bool `json:"peers_inspect"`
	PieceStates       bool `json:"piece_states"`
	MoveLocation      bool `json:"move_location"`
	Rename            bool `json:"rename"`
	Recheck           bool `json:"recheck"`
	Reannounce        bool `json:"reannounce"`
	Preferences       bool `json:"preferences"`
	Logs              bool `json:"logs"`
	RSS               bool `json:"rss"`
	SearchPlugins     bool `json:"search_plugins"`
}

// ReleaseInfo stores parsed media release attributes used by agents to compare results.
type ReleaseInfo struct {
	CleanTitle string   `json:"clean_title,omitempty"`
	Year       int      `json:"year,omitempty"`
	Season     int      `json:"season,omitempty"`
	Episode    int      `json:"episode,omitempty"`
	Complete   bool     `json:"complete,omitempty"`
	Resolution string   `json:"resolution,omitempty"`
	Source     string   `json:"source,omitempty"`
	VideoCodec string   `json:"video_codec,omitempty"`
	HDR        []string `json:"hdr,omitempty"`
	Audio      string   `json:"audio,omitempty"`
	Channels   string   `json:"channels,omitempty"`
	Group      string   `json:"group,omitempty"`
	Editions   []string `json:"editions,omitempty"`
	IsBDMV     bool     `json:"is_bdmv,omitempty"`
	IsBDISO    bool     `json:"is_bdiso,omitempty"`
	IsRemux    bool     `json:"is_remux,omitempty"`
}

// SearchResult is a normalized search hit across Torznab, qBittorrent plugins, and public indexers.
type SearchResult struct {
	Title          string       `json:"title"`
	Indexer        string       `json:"indexer"`
	SourceType     string       `json:"source_type"`
	InfoHash       string       `json:"info_hash,omitempty"`
	MagnetURI      string       `json:"magnet_uri,omitempty"`
	DownloadURL    string       `json:"download_url,omitempty"`
	DetailsURL     string       `json:"details_url,omitempty"`
	Size           int64        `json:"size"`
	Seeders        int          `json:"seeders"`
	Leechers       int          `json:"leechers"`
	Category       string       `json:"category,omitempty"`
	PublishedAt    *time.Time   `json:"published_at,omitempty"`
	Freeleech      bool         `json:"freeleech,omitempty"`
	DownloadFactor float64      `json:"download_factor,omitempty"`
	UploadFactor   float64      `json:"upload_factor,omitempty"`
	Private        bool         `json:"private,omitempty"`
	Release        *ReleaseInfo `json:"release,omitempty"`
	Score          float64      `json:"score"`
	ScoreReasons   []string     `json:"score_reasons,omitempty"`
}

// RSSFeed represents a configured RSS/Atom feed subscription.
type RSSFeed struct {
	Name        string    `json:"name" yaml:"name"`
	URL         string    `json:"url" yaml:"url"`
	Enabled     bool      `json:"enabled" yaml:"enabled"`
	Profile     string    `json:"profile,omitempty" yaml:"profile,omitempty"`
	LastFetched time.Time `json:"last_fetched,omitempty" yaml:"-"`
	LastError   string    `json:"last_error,omitempty" yaml:"-"`
}

// RSSItem represents one parsed entry from an RSS or Atom feed.
type RSSItem struct {
	Feed        string    `json:"feed"`
	ID          string    `json:"id"`
	Title       string    `json:"title"`
	Link        string    `json:"link"`
	TorrentURL  string    `json:"torrent_url,omitempty"`
	MagnetURI   string    `json:"magnet_uri,omitempty"`
	Size        int64     `json:"size,omitempty"`
	PublishedAt time.Time `json:"published_at,omitempty"`
	Category    string    `json:"category,omitempty"`
}

// RSSRule aligns with qBittorrent RSS auto-download rules with PT/agent enhancements.
type RSSRule struct {
	Name             string   `json:"name" yaml:"name"`
	Enabled          bool     `json:"enabled" yaml:"enabled"`
	Feeds            []string `json:"feeds,omitempty" yaml:"feeds,omitempty"`
	MustContain      string   `json:"must_contain,omitempty" yaml:"must_contain,omitempty"`
	MustNotContain   string   `json:"must_not_contain,omitempty" yaml:"must_not_contain,omitempty"`
	UseRegex         bool     `json:"use_regex,omitempty" yaml:"use_regex,omitempty"`
	EpisodeFilter    string   `json:"episode_filter,omitempty" yaml:"episode_filter,omitempty"`
	SmartFilter      bool     `json:"smart_filter,omitempty" yaml:"smart_filter,omitempty"`
	MinSizeBytes     int64    `json:"min_size_bytes,omitempty" yaml:"min_size_bytes,omitempty"`
	MaxSizeBytes     int64    `json:"max_size_bytes,omitempty" yaml:"max_size_bytes,omitempty"`
	FreeleechOnly    bool     `json:"freeleech_only,omitempty" yaml:"freeleech_only,omitempty"`
	AssignedCategory string   `json:"assigned_category,omitempty" yaml:"assigned_category,omitempty"`
	Tags             []string `json:"tags,omitempty" yaml:"tags,omitempty"`
	SavePath         string   `json:"save_path,omitempty" yaml:"save_path,omitempty"`
	TargetProfile    string   `json:"target_profile,omitempty" yaml:"target_profile,omitempty"`
	AddPaused        bool     `json:"add_paused,omitempty" yaml:"add_paused,omitempty"`
}

// MetaFile represents a single file declared inside a .torrent metainfo file.
type MetaFile struct {
	Path   string `json:"path"`
	Length int64  `json:"length"`
}

// TorrentMeta captures parsed static metadata from a .torrent file or magnet link.
type TorrentMeta struct {
	Format          string     `json:"format"` // v1, v2, hybrid, magnet
	InfoHashV1      string     `json:"info_hash_v1,omitempty"`
	InfoHashV2      string     `json:"info_hash_v2,omitempty"`
	Name            string     `json:"name"`
	Private         bool       `json:"private"`
	Source          string     `json:"source,omitempty"`
	Announce        string     `json:"announce,omitempty"`
	AnnounceList    [][]string `json:"announce_list,omitempty"`
	URLList         []string   `json:"url_list,omitempty"`
	PieceLength     int64      `json:"piece_length,omitempty"`
	PieceCount      int        `json:"piece_count,omitempty"`
	TotalSize       int64      `json:"total_size"`
	Files           []MetaFile `json:"files,omitempty"`
	FileCount       int        `json:"file_count"`
	Comment         string     `json:"comment,omitempty"`
	CreatedBy       string     `json:"created_by,omitempty"`
	CreationDate    int64      `json:"creation_date,omitempty"`
	IsBDMV          bool       `json:"is_bdmv"`
	IsBDISO         bool       `json:"is_bdiso"`
	MagnetURI       string     `json:"magnet_uri,omitempty"`
	ContainsPasskey bool       `json:"contains_passkey,omitempty"`
}

// AuditIssue reports one finding from a PT/BD compliance audit.
type AuditIssue struct {
	Severity string `json:"severity"` // error, warning, info
	Code     string `json:"code"`
	Message  string `json:"message"`
	Hint     string `json:"hint,omitempty"`
}

// AuditReport summarizes the compliance audit of a .torrent file or release directory.
type AuditReport struct {
	Target                string       `json:"target"`
	Passed                bool         `json:"passed"`
	PTReady               bool         `json:"pt_ready"`
	BDCompliant           bool         `json:"bd_compliant"`
	RecommendedPieceBytes int64        `json:"recommended_piece_bytes,omitempty"`
	Meta                  *TorrentMeta `json:"meta,omitempty"`
	Issues                []AuditIssue `json:"issues"`
}

// CrossSeedCandidate describes a safe hardlink cross-seed opportunity.
type CrossSeedCandidate struct {
	SourceProfile   string   `json:"source_profile"`
	SourceHash      string   `json:"source_hash"`
	Name            string   `json:"name"`
	Size            int64    `json:"size"`
	SavePath        string   `json:"save_path"`
	ContentPath     string   `json:"content_path,omitempty"`
	Ready           bool     `json:"ready"`
	Blockers        []string `json:"blockers,omitempty"`
	RecommendedStep string   `json:"recommended_step"`
}
