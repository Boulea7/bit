package transmission

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Options configures a Transmission JSON-RPC adapter.
type Options struct {
	Profile     string
	BaseURL     string
	Username    string
	Password    string
	Timeout     time.Duration
	InsecureTLS bool
}

// Client implements core.Backend for Transmission RPC.
type Client struct {
	opts       Options
	rpcURL     string
	httpClient *http.Client

	mu        sync.Mutex
	sessionID string
}

// New constructs a Transmission RPC client.
func New(opts Options) (*Client, error) {
	if strings.TrimSpace(opts.BaseURL) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "transmission url is required"}
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 20 * time.Second
	}
	rpcURL := strings.TrimRight(opts.BaseURL, "/")
	if !strings.HasSuffix(rpcURL, "/transmission/rpc") {
		rpcURL += "/transmission/rpc"
	}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	if opts.InsecureTLS {
		transport.TLSClientConfig = &tls.Config{InsecureSkipVerify: true}
	}
	return &Client{
		opts:       opts,
		rpcURL:     rpcURL,
		httpClient: &http.Client{Timeout: opts.Timeout, Transport: transport},
	}, nil
}

func (c *Client) Name() string           { return c.opts.Profile }
func (c *Client) Kind() core.BackendKind { return core.BackendTransmission }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted:     true,
		FilePriority:      true,
		Tags:              true,
		QueuePriority:     true,
		PerTorrentLimits:  true,
		ShareLimits:       true,
		GlobalLimits:      true,
		AltSpeed:          true,
		TrackerManagement: true,
		PeersInspect:      true,
		MoveLocation:      true,
		Rename:            true,
		Recheck:           true,
		Reannounce:        true,
		Preferences:       true,
	}
}

type rpcRequest struct {
	Method    string         `json:"method"`
	Arguments map[string]any `json:"arguments,omitempty"`
}

type rpcResponse struct {
	Result    string          `json:"result"`
	Arguments json.RawMessage `json:"arguments"`
}

func (c *Client) call(ctx context.Context, method string, args map[string]any, out any) error {
	payload, err := json.Marshal(rpcRequest{Method: method, Arguments: args})
	if err != nil {
		return err
	}

	// Retry once on 409 Conflict to negotiate X-Transmission-Session-Id.
	for attempt := 0; attempt < 2; attempt++ {
		req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.rpcURL, bytes.NewReader(payload))
		if err != nil {
			return err
		}
		req.Header.Set("Content-Type", "application/json")
		if c.opts.Username != "" {
			req.SetBasicAuth(c.opts.Username, c.opts.Password)
		}
		c.mu.Lock()
		sid := c.sessionID
		c.mu.Unlock()
		if sid != "" {
			req.Header.Set("X-Transmission-Session-Id", sid)
		}

		resp, err := c.httpClient.Do(req)
		if err != nil {
			return err
		}
		body, readErr := io.ReadAll(resp.Body)
		resp.Body.Close()
		if readErr != nil {
			return readErr
		}
		if resp.StatusCode == http.StatusConflict {
			newSID := resp.Header.Get("X-Transmission-Session-Id")
			if newSID != "" {
				c.mu.Lock()
				c.sessionID = newSID
				c.mu.Unlock()
				continue
			}
		}
		if resp.StatusCode == http.StatusUnauthorized || resp.StatusCode == http.StatusForbidden {
			return &core.AppError{Code: core.ErrCodeAuthFailed, Message: "transmission authentication failed"}
		}
		if resp.StatusCode >= 400 {
			return &core.AppError{Code: core.ErrCodeBackendError, Message: fmt.Sprintf("transmission HTTP %d: %s", resp.StatusCode, strings.TrimSpace(string(body)))}
		}
		var rpcResp rpcResponse
		if err := json.Unmarshal(body, &rpcResp); err != nil {
			return err
		}
		if rpcResp.Result != "success" {
			return &core.AppError{Code: core.ErrCodeBackendError, Message: "transmission RPC error: " + rpcResp.Result}
		}
		if out != nil && len(rpcResp.Arguments) > 0 {
			return json.Unmarshal(rpcResp.Arguments, out)
		}
		return nil
	}
	return &core.AppError{Code: core.ErrCodeBackendError, Message: "transmission session negotiation failed"}
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

var trFields = []string{
	"id", "hashString", "name", "status", "percentDone", "totalSize", "downloadedEver",
	"uploadedEver", "rateDownload", "rateUpload", "uploadRatio", "eta", "peersSendingToUs",
	"peersGettingFromUs", "queuePosition", "labels", "downloadDir", "isPrivate", "comment",
	"addedDate", "doneDate", "secondsSeeding", "downloadLimit", "downloadLimited", "uploadLimit",
	"uploadLimited", "seedRatioLimit", "seedIdleLimit", "errorString", "trackers", "magnetLink",
}

type trTorrent struct {
	ID              int      `json:"id"`
	HashString      string   `json:"hashString"`
	Name            string   `json:"name"`
	Status          int      `json:"status"`
	PercentDone     float64  `json:"percentDone"`
	TotalSize       int64    `json:"totalSize"`
	DownloadedEver  int64    `json:"downloadedEver"`
	UploadedEver    int64    `json:"uploadedEver"`
	RateDownload    int64    `json:"rateDownload"`
	RateUpload      int64    `json:"rateUpload"`
	UploadRatio     float64  `json:"uploadRatio"`
	ETA             int64    `json:"eta"`
	PeersSending    int      `json:"peersSendingToUs"`
	PeersGetting    int      `json:"peersGettingFromUs"`
	QueuePosition   int      `json:"queuePosition"`
	Labels          []string `json:"labels"`
	DownloadDir     string   `json:"downloadDir"`
	IsPrivate       bool     `json:"isPrivate"`
	Comment         string   `json:"comment"`
	AddedDate       int64    `json:"addedDate"`
	DoneDate        int64    `json:"doneDate"`
	SecondsSeeding  int64    `json:"secondsSeeding"`
	DownloadLimitKB int64    `json:"downloadLimit"`
	DownloadLimited bool     `json:"downloadLimited"`
	UploadLimitKB   int64    `json:"uploadLimit"`
	UploadLimited   bool     `json:"uploadLimited"`
	SeedRatioLimit  float64  `json:"seedRatioLimit"`
	SeedIdleLimit   int64    `json:"seedIdleLimit"`
	ErrorString     string   `json:"errorString"`
	MagnetLink      string   `json:"magnetLink"`
	Trackers        []struct {
		Announce string `json:"announce"`
		Tier     int    `json:"tier"`
	} `json:"trackers"`
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	args := map[string]any{"fields": trFields}
	if len(f.Hashes) > 0 {
		args["ids"] = f.Hashes
	}
	var resp struct {
		Torrents []trTorrent `json:"torrents"`
	}
	if err := c.call(ctx, "torrent-get", args, &resp); err != nil {
		return nil, err
	}
	out := make([]core.Torrent, 0, len(resp.Torrents))
	for _, it := range resp.Torrents {
		t := convertTRTorrent(c.opts.Profile, it)
		if f.Query != "" && !strings.Contains(strings.ToLower(t.Name), strings.ToLower(f.Query)) {
			continue
		}
		if f.Tag != "" && !containsFold(t.Tags, f.Tag) {
			continue
		}
		if f.Category != "" && !containsFold(t.Tags, f.Category) {
			continue
		}
		if f.State != "" && !strings.EqualFold(f.State, "all") && string(t.State) != strings.ToLower(f.State) {
			continue
		}
		out = append(out, t)
	}
	if f.Offset > 0 {
		if f.Offset >= len(out) {
			return []core.Torrent{}, nil
		}
		out = out[f.Offset:]
	}
	if f.Limit > 0 && f.Limit < len(out) {
		out = out[:f.Limit]
	}
	return out, nil
}

func (c *Client) GetTorrent(ctx context.Context, hash string) (*core.Torrent, error) {
	items, err := c.ListTorrents(ctx, core.ListFilter{Hashes: []string{hash}})
	if err != nil {
		return nil, err
	}
	if len(items) == 0 {
		return nil, core.NewNotFoundError("torrent", hash)
	}
	return &items[0], nil
}

func (c *Client) AddTorrent(ctx context.Context, opts core.AddOptions) (*core.AddResult, error) {
	args := map[string]any{
		"paused": opts.Paused,
	}
	rawBytes := opts.TorrentBytes
	if len(rawBytes) == 0 && opts.Source != "" && !strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?") &&
		!strings.HasPrefix(strings.ToLower(opts.Source), "http://") && !strings.HasPrefix(strings.ToLower(opts.Source), "https://") {
		if b, err := os.ReadFile(opts.Source); err == nil {
			rawBytes = b
		}
	}
	if len(rawBytes) > 0 {
		args["metainfo"] = base64.StdEncoding.EncodeToString(rawBytes)
	} else if opts.Source != "" {
		args["filename"] = opts.Source
	} else {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "source or torrent bytes required"}
	}
	if opts.SavePath != "" {
		args["download-dir"] = opts.SavePath
	}
	labels := append([]string(nil), opts.Tags...)
	if opts.Category != "" {
		labels = append(labels, opts.Category)
	}
	if len(labels) > 0 {
		args["labels"] = labels
	}

	var resp struct {
		Added     *trTorrent `json:"torrent-added"`
		Duplicate *trTorrent `json:"torrent-duplicate"`
	}
	if err := c.call(ctx, "torrent-add", args, &resp); err != nil {
		return nil, err
	}
	added := resp.Added
	if added == nil {
		added = resp.Duplicate
	}
	res := &core.AddResult{Profile: c.opts.Profile, BackendKind: core.BackendTransmission}
	if added != nil {
		res.Hash = strings.ToLower(added.HashString)
		res.Name = added.Name
	}
	return res, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "torrent-start", idsArg(hashes), nil)
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "torrent-stop", idsArg(hashes), nil)
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	args := idsArg(hashes)
	args["delete-local-data"] = deleteFiles
	return c.call(ctx, "torrent-remove", args, nil)
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "torrent-verify", idsArg(hashes), nil)
}

func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "torrent-reannounce", idsArg(hashes), nil)
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	var resp struct {
		Torrents []struct {
			Files []struct {
				Name           string `json:"name"`
				Length         int64  `json:"length"`
				BytesCompleted int64  `json:"bytesCompleted"`
			} `json:"files"`
			FileStats []struct {
				Wanted   bool `json:"wanted"`
				Priority int  `json:"priority"`
			} `json:"fileStats"`
		} `json:"torrents"`
	}
	if err := c.call(ctx, "torrent-get", map[string]any{"ids": []string{hash}, "fields": []string{"files", "fileStats"}}, &resp); err != nil {
		return nil, err
	}
	if len(resp.Torrents) == 0 {
		return nil, core.NewNotFoundError("torrent", hash)
	}
	tr := resp.Torrents[0]
	out := make([]core.TorrentFile, 0, len(tr.Files))
	for i, f := range tr.Files {
		prog := 0.0
		if f.Length > 0 {
			prog = float64(f.BytesCompleted) / float64(f.Length)
		}
		prio := core.PriorityNormal
		if i < len(tr.FileStats) {
			if !tr.FileStats[i].Wanted {
				prio = core.PrioritySkip
			} else if tr.FileStats[i].Priority > 0 {
				prio = core.PriorityHigh
			}
		}
		out = append(out, core.TorrentFile{Index: i, Path: f.Name, Size: f.Length, Progress: prog, Priority: prio})
	}
	return out, nil
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	args := map[string]any{"ids": []string{hash}}
	switch priority {
	case core.PrioritySkip:
		args["files-unwanted"] = fileIndices
	case core.PriorityHigh, core.PriorityMax:
		args["files-wanted"] = fileIndices
		args["priority-high"] = fileIndices
	default:
		args["files-wanted"] = fileIndices
		args["priority-normal"] = fileIndices
	}
	return c.call(ctx, "torrent-set", args, nil)
}

func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	var resp struct {
		Torrents []struct {
			TrackerStats []struct {
				Announce              string `json:"announce"`
				Tier                  int    `json:"tier"`
				SeederCount           int    `json:"seederCount"`
				LeecherCount          int    `json:"leecherCount"`
				DownloadCount         int    `json:"downloadCount"`
				LastAnnounceResult    string `json:"lastAnnounceResult"`
				LastAnnounceSucceeded bool   `json:"lastAnnounceSucceeded"`
			} `json:"trackerStats"`
		} `json:"torrents"`
	}
	if err := c.call(ctx, "torrent-get", map[string]any{"ids": []string{hash}, "fields": []string{"trackerStats"}}, &resp); err != nil {
		return nil, err
	}
	if len(resp.Torrents) == 0 {
		return nil, core.NewNotFoundError("torrent", hash)
	}
	out := make([]core.Tracker, 0, len(resp.Torrents[0].TrackerStats))
	for _, ts := range resp.Torrents[0].TrackerStats {
		st := "working"
		if !ts.LastAnnounceSucceeded && ts.LastAnnounceResult != "" {
			st = "error"
		}
		out = append(out, core.Tracker{
			URL:           core.RedactURL(ts.Announce),
			Status:        st,
			Tier:          ts.Tier,
			NumSeeds:      ts.SeederCount,
			NumLeeches:    ts.LeecherCount,
			NumDownloaded: ts.DownloadCount,
			Message:       core.RedactString(ts.LastAnnounceResult),
		})
	}
	return out, nil
}

func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	var resp struct {
		Torrents []struct {
			Peers []struct {
				Address    string  `json:"address"`
				Port       int     `json:"port"`
				ClientName string  `json:"clientName"`
				Progress   float64 `json:"progress"`
				RateToUs   int64   `json:"rateToClient"`
				RateToPeer int64   `json:"rateToPeer"`
				FlagStr    string  `json:"flagStr"`
			} `json:"peers"`
		} `json:"torrents"`
	}
	if err := c.call(ctx, "torrent-get", map[string]any{"ids": []string{hash}, "fields": []string{"peers"}}, &resp); err != nil {
		return nil, err
	}
	if len(resp.Torrents) == 0 {
		return nil, core.NewNotFoundError("torrent", hash)
	}
	out := make([]core.Peer, 0, len(resp.Torrents[0].Peers))
	for _, p := range resp.Torrents[0].Peers {
		out = append(out, core.Peer{
			Address:       p.Address,
			Port:          p.Port,
			Client:        p.ClientName,
			Progress:      p.Progress,
			DownloadSpeed: p.RateToUs,
			UploadSpeed:   p.RateToPeer,
			Flags:         p.FlagStr,
		})
	}
	return out, nil
}

func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	return nil, core.NewUnsupportedError(core.BackendTransmission, "GetPieceStates")
}

func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	return c.call(ctx, "torrent-set", map[string]any{"ids": []string{hash}, "trackerAdd": urls}, nil)
}

func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	return core.NewUnsupportedError(core.BackendTransmission, "EditTracker")
}

func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendTransmission, "RemoveTrackers by URL")
}

func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	args := idsArg(hashes)
	args["location"] = location
	args["move"] = true
	return c.call(ctx, "torrent-set-location", args, nil)
}

func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	t, err := c.GetTorrent(ctx, hash)
	if err != nil {
		return err
	}
	return c.call(ctx, "torrent-rename-path", map[string]any{
		"ids":  []string{hash},
		"path": t.Name,
		"name": name,
	}, nil)
}

func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return c.call(ctx, "torrent-rename-path", map[string]any{
		"ids":  []string{hash},
		"path": oldPath,
		"name": newPath,
	}, nil)
}

func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	var method string
	switch action {
	case core.QueueTop:
		method = "queue-move-top"
	case core.QueueUp:
		method = "queue-move-up"
	case core.QueueDown:
		method = "queue-move-down"
	case core.QueueBottom:
		method = "queue-move-bottom"
	default:
		return &core.AppError{Code: core.ErrCodeInvalidInput, Message: "invalid queue action"}
	}
	return c.call(ctx, method, idsArg(hashes), nil)
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	args := idsArg(hashes)
	if limits.DownloadLimit != nil {
		if *limits.DownloadLimit <= 0 {
			args["downloadLimited"] = false
		} else {
			args["downloadLimited"] = true
			args["downloadLimit"] = *limits.DownloadLimit / 1000
		}
	}
	if limits.UploadLimit != nil {
		if *limits.UploadLimit <= 0 {
			args["uploadLimited"] = false
		} else {
			args["uploadLimited"] = true
			args["uploadLimit"] = *limits.UploadLimit / 1000
		}
	}
	if limits.RatioLimit != nil {
		args["seedRatioMode"] = 1
		args["seedRatioLimit"] = *limits.RatioLimit
	}
	if limits.SeedingTimeLimit != nil {
		args["seedIdleMode"] = 1
		args["seedIdleLimit"] = *limits.SeedingTimeLimit
	}
	return c.call(ctx, "torrent-set", args, nil)
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	if flags.ForceStart != nil && *flags.ForceStart {
		return c.call(ctx, "torrent-start-now", idsArg(hashes), nil)
	}
	return core.NewUnsupportedError(core.BackendTransmission, "SetTorrentFlags (sequential/super-seeding)")
}

func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	return nil, core.NewUnsupportedError(core.BackendTransmission, "ListCategories (use tags/labels)")
}

func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error {
	return core.NewUnsupportedError(core.BackendTransmission, "CreateCategory")
}

func (c *Client) EditCategory(ctx context.Context, name, savePath string) error {
	return core.NewUnsupportedError(core.BackendTransmission, "EditCategory")
}

func (c *Client) RemoveCategories(ctx context.Context, names []string) error {
	return core.NewUnsupportedError(core.BackendTransmission, "RemoveCategories")
}

func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	return c.AddTags(ctx, hashes, []string{category})
}

func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	items, err := c.ListTorrents(ctx, core.ListFilter{})
	if err != nil {
		return nil, err
	}
	seen := make(map[string]bool)
	out := make([]string, 0)
	for _, it := range items {
		for _, tag := range it.Tags {
			if !seen[tag] {
				seen[tag] = true
				out = append(out, tag)
			}
		}
	}
	return out, nil
}

func (c *Client) CreateTags(ctx context.Context, tags []string) error { return nil }
func (c *Client) DeleteTags(ctx context.Context, tags []string) error { return nil }

func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	for _, h := range hashes {
		t, err := c.GetTorrent(ctx, h)
		if err != nil {
			return err
		}
		merged := append([]string(nil), t.Tags...)
		for _, tag := range tags {
			if !containsFold(merged, tag) {
				merged = append(merged, tag)
			}
		}
		if err := c.call(ctx, "torrent-set", map[string]any{"ids": []string{h}, "labels": merged}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	for _, h := range hashes {
		t, err := c.GetTorrent(ctx, h)
		if err != nil {
			return err
		}
		kept := make([]string, 0, len(t.Tags))
		for _, existing := range t.Tags {
			if !containsFold(tags, existing) {
				kept = append(kept, existing)
			}
		}
		if err := c.call(ctx, "torrent-set", map[string]any{"ids": []string{h}, "labels": kept}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	var stats struct {
		ActiveTorrentCount int   `json:"activeTorrentCount"`
		TorrentCount       int   `json:"torrentCount"`
		DownloadSpeed      int64 `json:"downloadSpeed"`
		UploadSpeed        int64 `json:"uploadSpeed"`
		CumulativeStats    struct {
			DownloadedBytes int64 `json:"downloadedBytes"`
			UploadedBytes   int64 `json:"uploadedBytes"`
		} `json:"cumulative-stats"`
	}
	if err := c.call(ctx, "session-stats", nil, &stats); err != nil {
		return nil, err
	}
	var sess struct {
		Version         string `json:"version"`
		AltSpeedEnabled bool   `json:"alt-speed-enabled"`
		SpeedLimitDown  int64  `json:"speed-limit-down"`
		SpeedLimitDownE bool   `json:"speed-limit-down-enabled"`
		SpeedLimitUp    int64  `json:"speed-limit-up"`
		SpeedLimitUpE   bool   `json:"speed-limit-up-enabled"`
	}
	_ = c.call(ctx, "session-get", nil, &sess)
	var dlLim, upLim int64
	if sess.SpeedLimitDownE {
		dlLim = sess.SpeedLimitDown * 1000
	}
	if sess.SpeedLimitUpE {
		upLim = sess.SpeedLimitUp * 1000
	}
	return &core.TransferStats{
		Profile:          c.opts.Profile,
		BackendKind:      core.BackendTransmission,
		BackendVersion:   "Transmission " + sess.Version,
		DownloadSpeed:    stats.DownloadSpeed,
		UploadSpeed:      stats.UploadSpeed,
		DownloadedTotal:  stats.CumulativeStats.DownloadedBytes,
		UploadedTotal:    stats.CumulativeStats.UploadedBytes,
		DownloadLimit:    dlLim,
		UploadLimit:      upLim,
		AltSpeedEnabled:  sess.AltSpeedEnabled,
		ConnectionStatus: "connected",
		ActiveTorrents:   stats.ActiveTorrentCount,
		TotalTorrents:    stats.TorrentCount,
	}, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	args := map[string]any{}
	if limits.DownloadLimit != nil {
		if *limits.DownloadLimit <= 0 {
			args["speed-limit-down-enabled"] = false
		} else {
			args["speed-limit-down-enabled"] = true
			args["speed-limit-down"] = *limits.DownloadLimit / 1000
		}
	}
	if limits.UploadLimit != nil {
		if *limits.UploadLimit <= 0 {
			args["speed-limit-up-enabled"] = false
		} else {
			args["speed-limit-up-enabled"] = true
			args["speed-limit-up"] = *limits.UploadLimit / 1000
		}
	}
	return c.call(ctx, "session-set", args, nil)
}

func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	var sess struct {
		Alt bool `json:"alt-speed-enabled"`
	}
	if err := c.call(ctx, "session-get", map[string]any{"fields": []string{"alt-speed-enabled"}}, &sess); err != nil {
		return false, err
	}
	next := !sess.Alt
	err := c.call(ctx, "session-set", map[string]any{"alt-speed-enabled": next}, nil)
	return next, err
}

func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	return core.NewUnsupportedError(core.BackendTransmission, "BanPeers")
}

func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	var out map[string]any
	err := c.call(ctx, "session-get", nil, &out)
	return out, err
}

func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	return c.call(ctx, "session-set", prefs, nil)
}

func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	return nil, core.NewUnsupportedError(core.BackendTransmission, "GetLogs")
}

func idsArg(hashes []string) map[string]any {
	if len(hashes) == 0 || (len(hashes) == 1 && strings.EqualFold(hashes[0], "all")) {
		return map[string]any{}
	}
	return map[string]any{"ids": hashes}
}

func convertTRTorrent(profile string, it trTorrent) core.Torrent {
	state := core.StateUnknown
	switch it.Status {
	case 0:
		state = core.StateStopped
	case 1, 2:
		state = core.StateChecking
	case 3:
		state = core.StateQueuedDL
	case 4:
		state = core.StateDownloading
	case 5:
		state = core.StateQueuedUP
	case 6:
		state = core.StateSeeding
	}
	var dlLim, upLim int64
	if it.DownloadLimited {
		dlLim = it.DownloadLimitKB * 1000
	}
	if it.UploadLimited {
		upLim = it.UploadLimitKB * 1000
	}
	tracker := ""
	if len(it.Trackers) > 0 {
		tracker = it.Trackers[0].Announce
	}
	return core.RedactTorrent(core.Torrent{
		Profile:          profile,
		BackendKind:      core.BackendTransmission,
		Hash:             strings.ToLower(it.HashString),
		Name:             it.Name,
		State:            state,
		Progress:         it.PercentDone,
		Size:             it.TotalSize,
		TotalSize:        it.TotalSize,
		Downloaded:       it.DownloadedEver,
		Uploaded:         it.UploadedEver,
		DownloadSpeed:    it.RateDownload,
		UploadSpeed:      it.RateUpload,
		Ratio:            it.UploadRatio,
		ETA:              it.ETA,
		NumSeeds:         it.PeersSending,
		NumLeeches:       it.PeersGetting,
		Priority:         it.QueuePosition,
		Tags:             it.Labels,
		SavePath:         it.DownloadDir,
		Tracker:          tracker,
		Private:          it.IsPrivate,
		DownloadLimit:    dlLim,
		UploadLimit:      upLim,
		RatioLimit:       it.SeedRatioLimit,
		SeedingTimeLimit: it.SeedIdleLimit,
		SeedingTime:      it.SecondsSeeding,
		AddedAt:          it.AddedDate,
		CompletedAt:      it.DoneDate,
		MagnetURI:        it.MagnetLink,
		Comment:          it.Comment,
		Error:            it.ErrorString,
	})
}

func containsFold(list []string, target string) bool {
	for _, s := range list {
		if strings.EqualFold(s, target) {
			return true
		}
	}
	return false
}
