package core

import "context"

// Backend defines the unified control interface implemented by the native engine and all external client adapters.
type Backend interface {
	Name() string
	Kind() BackendKind
	Capabilities() Capabilities
	Ping(ctx context.Context) (*TransferStats, error)

	ListTorrents(ctx context.Context, filter ListFilter) ([]Torrent, error)
	GetTorrent(ctx context.Context, hash string) (*Torrent, error)
	AddTorrent(ctx context.Context, opts AddOptions) (*AddResult, error)

	StartTorrents(ctx context.Context, hashes []string) error
	StopTorrents(ctx context.Context, hashes []string) error
	RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error
	RecheckTorrents(ctx context.Context, hashes []string) error
	ReannounceTorrents(ctx context.Context, hashes []string) error

	GetFiles(ctx context.Context, hash string) ([]TorrentFile, error)
	SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority FilePriority) error
	GetTrackers(ctx context.Context, hash string) ([]Tracker, error)
	GetPeers(ctx context.Context, hash string) ([]Peer, error)
	GetPieceStates(ctx context.Context, hash string) ([]int, error)

	AddTrackers(ctx context.Context, hash string, urls []string) error
	EditTracker(ctx context.Context, hash, origURL, newURL string) error
	RemoveTrackers(ctx context.Context, hash string, urls []string) error

	SetLocation(ctx context.Context, hashes []string, location string) error
	RenameTorrent(ctx context.Context, hash, name string) error
	RenameFile(ctx context.Context, hash, oldPath, newPath string) error
	SetQueuePriority(ctx context.Context, hashes []string, action QueueAction) error
	SetTorrentLimits(ctx context.Context, hashes []string, limits LimitOptions) error
	SetTorrentFlags(ctx context.Context, hashes []string, flags FlagOptions) error

	ListCategories(ctx context.Context) ([]Category, error)
	CreateCategory(ctx context.Context, name, savePath string) error
	EditCategory(ctx context.Context, name, savePath string) error
	RemoveCategories(ctx context.Context, names []string) error
	SetCategory(ctx context.Context, hashes []string, category string) error

	ListTags(ctx context.Context) ([]string, error)
	CreateTags(ctx context.Context, tags []string) error
	DeleteTags(ctx context.Context, tags []string) error
	AddTags(ctx context.Context, hashes []string, tags []string) error
	RemoveTags(ctx context.Context, hashes []string, tags []string) error

	GetTransferStats(ctx context.Context) (*TransferStats, error)
	SetGlobalLimits(ctx context.Context, limits GlobalLimitOptions) error
	ToggleAltSpeed(ctx context.Context) (bool, error)
	BanPeers(ctx context.Context, peers []string) error

	GetPreferences(ctx context.Context) (map[string]any, error)
	SetPreferences(ctx context.Context, prefs map[string]any) error
	GetLogs(ctx context.Context, limit int) ([]LogEntry, error)
}

// RemoteSearchBackend is optionally implemented by backends with built-in search plugins (such as qBittorrent).
type RemoteSearchBackend interface {
	SearchRemote(ctx context.Context, query, category string, limit int) ([]SearchResult, error)
}

// RemoteRSSBackend is optionally implemented by backends with native RSS feeds and rules (such as qBittorrent).
type RemoteRSSBackend interface {
	ListRemoteRSSFeeds(ctx context.Context) ([]RSSFeed, error)
	AddRemoteRSSFeed(ctx context.Context, url, path string) error
	RemoveRemoteRSSFeed(ctx context.Context, path string) error
	ListRemoteRSSRules(ctx context.Context) ([]RSSRule, error)
	SetRemoteRSSRule(ctx context.Context, rule RSSRule) error
	RemoveRemoteRSSRule(ctx context.Context, name string) error
}

// StreamBackend is optionally implemented by backends that serve HTTP range streams (native engine and rqbit).
type StreamBackend interface {
	StreamURL(ctx context.Context, hash string, fileIndex int) (string, error)
}
