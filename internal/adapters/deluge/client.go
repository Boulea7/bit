package deluge

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/cookiejar"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Options configures a Deluge Web JSON-RPC adapter.
type Options struct {
	Profile     string
	BaseURL     string
	Password    string
	Timeout     time.Duration
	InsecureTLS bool
}

// Client implements core.Backend for Deluge Web JSON-RPC (/json).
type Client struct {
	opts       Options
	endpoint   string
	httpClient *http.Client
	reqID      atomic.Int64

	mu       sync.Mutex
	loggedIn bool
}

// New constructs a Deluge Web JSON-RPC client.
func New(opts Options) (*Client, error) {
	if strings.TrimSpace(opts.BaseURL) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "deluge url is required"}
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 20 * time.Second
	}
	ep := strings.TrimRight(opts.BaseURL, "/")
	if !strings.HasSuffix(ep, "/json") {
		ep += "/json"
	}
	jar, _ := cookiejar.New(nil)
	transport := http.DefaultTransport.(*http.Transport).Clone()
	if opts.InsecureTLS {
		transport.TLSClientConfig = &tls.Config{InsecureSkipVerify: true}
	}
	return &Client{
		opts:       opts,
		endpoint:   ep,
		httpClient: &http.Client{Jar: jar, Timeout: opts.Timeout, Transport: transport},
	}, nil
}

func (c *Client) Name() string           { return c.opts.Profile }
func (c *Client) Kind() core.BackendKind { return core.BackendDeluge }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted:     true,
		FilePriority:      true,
		Sequential:        true,
		Categories:        true,
		QueuePriority:     true,
		PerTorrentLimits:  true,
		ShareLimits:       true,
		GlobalLimits:      true,
		TrackerManagement: true,
		PeersInspect:      true,
		MoveLocation:      true,
		Recheck:           true,
		Reannounce:        true,
		Preferences:       true,
	}
}

type rpcReq struct {
	ID     int64  `json:"id"`
	Method string `json:"method"`
	Params []any  `json:"params"`
}

type rpcResp struct {
	ID     int64           `json:"id"`
	Result json.RawMessage `json:"result"`
	Error  *struct {
		Message string `json:"message"`
		Code    int    `json:"code"`
	} `json:"error"`
}

func (c *Client) ensureAuth(ctx context.Context) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.loggedIn {
		return nil
	}
	var ok bool
	if err := c.rawCall(ctx, "auth.login", []any{c.opts.Password}, &ok); err != nil {
		return err
	}
	if !ok {
		return &core.AppError{Code: core.ErrCodeAuthFailed, Message: "deluge web login rejected password"}
	}
	c.loggedIn = true
	return nil
}

func (c *Client) call(ctx context.Context, method string, params []any, out any) error {
	if err := c.ensureAuth(ctx); err != nil {
		return err
	}
	return c.rawCall(ctx, method, params, out)
}

func (c *Client) rawCall(ctx context.Context, method string, params []any, out any) error {
	if params == nil {
		params = []any{}
	}
	body, err := json.Marshal(rpcReq{ID: c.reqID.Add(1), Method: method, Params: params})
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.endpoint, bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return err
	}
	raw, err := io.ReadAll(resp.Body)
	resp.Body.Close()
	if err != nil {
		return err
	}
	if resp.StatusCode >= 400 {
		return &core.AppError{Code: core.ErrCodeBackendError, Message: fmt.Sprintf("deluge HTTP %d", resp.StatusCode)}
	}
	var dec rpcResp
	if err := json.Unmarshal(raw, &dec); err != nil {
		return err
	}
	if dec.Error != nil {
		return &core.AppError{Code: core.ErrCodeBackendError, Message: "deluge RPC error: " + dec.Error.Message}
	}
	if out != nil && len(dec.Result) > 0 && string(dec.Result) != "null" {
		return json.Unmarshal(dec.Result, out)
	}
	return nil
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

var delugeFields = []string{
	"hash", "name", "state", "progress", "total_size", "total_done", "total_uploaded",
	"download_payload_rate", "upload_payload_rate", "ratio", "eta", "num_seeds", "num_peers",
	"queue", "label", "save_path", "private", "comment", "time_added", "seeding_time",
	"max_download_speed", "max_upload_speed", "stop_ratio", "trackers",
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	filterDict := map[string]any{}
	if len(f.Hashes) > 0 {
		filterDict["id"] = f.Hashes
	}
	if f.Category != "" {
		filterDict["label"] = f.Category
	}
	var res map[string]struct {
		Hash             string  `json:"hash"`
		Name             string  `json:"name"`
		State            string  `json:"state"`
		Progress         float64 `json:"progress"`
		TotalSize        int64   `json:"total_size"`
		TotalDone        int64   `json:"total_done"`
		TotalUploaded    int64   `json:"total_uploaded"`
		DownloadRate     int64   `json:"download_payload_rate"`
		UploadRate       int64   `json:"upload_payload_rate"`
		Ratio            float64 `json:"ratio"`
		ETA              int64   `json:"eta"`
		NumSeeds         int     `json:"num_seeds"`
		NumPeers         int     `json:"num_peers"`
		Queue            int     `json:"queue"`
		Label            string  `json:"label"`
		SavePath         string  `json:"save_path"`
		Private          bool    `json:"private"`
		Comment          string  `json:"comment"`
		TimeAdded        float64 `json:"time_added"`
		SeedingTime      int64   `json:"seeding_time"`
		MaxDownloadSpeed float64 `json:"max_download_speed"`
		MaxUploadSpeed   float64 `json:"max_upload_speed"`
		StopRatio        float64 `json:"stop_ratio"`
		Trackers         []struct {
			URL string `json:"url"`
		} `json:"trackers"`
	}
	if err := c.call(ctx, "core.get_torrents_status", []any{filterDict, delugeFields}, &res); err != nil {
		return nil, err
	}
	out := make([]core.Torrent, 0, len(res))
	for h, it := range res {
		if it.Hash == "" {
			it.Hash = h
		}
		tracker := ""
		if len(it.Trackers) > 0 {
			tracker = it.Trackers[0].URL
		}
		t := core.RedactTorrent(core.Torrent{
			Profile:       c.opts.Profile,
			BackendKind:   core.BackendDeluge,
			Hash:          strings.ToLower(it.Hash),
			Name:          it.Name,
			State:         normalizeDelugeState(it.State),
			RawState:      it.State,
			Progress:      it.Progress / 100.0,
			Size:          it.TotalSize,
			TotalSize:     it.TotalSize,
			Downloaded:    it.TotalDone,
			Uploaded:      it.TotalUploaded,
			DownloadSpeed: it.DownloadRate,
			UploadSpeed:   it.UploadRate,
			Ratio:         it.Ratio,
			ETA:           it.ETA,
			NumSeeds:      it.NumSeeds,
			NumLeeches:    it.NumPeers,
			Priority:      it.Queue,
			Category:      it.Label,
			SavePath:      it.SavePath,
			Tracker:       tracker,
			Private:       it.Private,
			Comment:       it.Comment,
			AddedAt:       int64(it.TimeAdded),
			SeedingTime:   it.SeedingTime,
			DownloadLimit: int64(it.MaxDownloadSpeed * 1024),
			UploadLimit:   int64(it.MaxUploadSpeed * 1024),
			RatioLimit:    it.StopRatio,
		})
		if f.Query != "" && !strings.Contains(strings.ToLower(t.Name), strings.ToLower(f.Query)) {
			continue
		}
		if f.State != "" && !strings.EqualFold(f.State, "all") && string(t.State) != strings.ToLower(f.State) {
			continue
		}
		out = append(out, t)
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
	delOpts := map[string]any{
		"add_paused": opts.Paused,
	}
	if opts.SavePath != "" {
		delOpts["download_location"] = opts.SavePath
	}
	if opts.Sequential {
		delOpts["sequential_download"] = true
	}
	if opts.DownloadLimit > 0 {
		delOpts["max_download_speed"] = float64(opts.DownloadLimit) / 1024.0
	}
	if opts.UploadLimit > 0 {
		delOpts["max_upload_speed"] = float64(opts.UploadLimit) / 1024.0
	}

	rawBytes := opts.TorrentBytes
	if len(rawBytes) == 0 && opts.Source != "" && !strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?") &&
		!strings.HasPrefix(strings.ToLower(opts.Source), "http://") && !strings.HasPrefix(strings.ToLower(opts.Source), "https://") {
		if b, err := os.ReadFile(opts.Source); err == nil {
			rawBytes = b
		}
	}

	var hash string
	switch {
	case len(rawBytes) > 0:
		name := opts.Filename
		if name == "" {
			name = "upload.torrent"
		}
		if err := c.call(ctx, "core.add_torrent_file", []any{name, base64.StdEncoding.EncodeToString(rawBytes), delOpts}, &hash); err != nil {
			return nil, err
		}
	case strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?"):
		if err := c.call(ctx, "core.add_torrent_magnet", []any{opts.Source, delOpts}, &hash); err != nil {
			return nil, err
		}
	case opts.Source != "":
		if err := c.call(ctx, "core.add_torrent_url", []any{opts.Source, delOpts}, &hash); err != nil {
			return nil, err
		}
	default:
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "source or torrent bytes required"}
	}
	if opts.Category != "" && hash != "" {
		_ = c.SetCategory(ctx, []string{hash}, opts.Category)
	}
	return &core.AddResult{Profile: c.opts.Profile, BackendKind: core.BackendDeluge, Hash: strings.ToLower(hash)}, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "core.resume_torrent", []any{hashes}, nil)
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "core.pause_torrent", []any{hashes}, nil)
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	return c.call(ctx, "core.remove_torrents", []any{hashes, deleteFiles}, nil)
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "core.force_recheck", []any{hashes}, nil)
}

func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	return c.call(ctx, "core.force_reannounce", []any{hashes}, nil)
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	var res struct {
		Files []struct {
			Index int    `json:"index"`
			Path  string `json:"path"`
			Size  int64  `json:"size"`
		} `json:"files"`
		Progress   []float64 `json:"file_progress"`
		Priorities []int     `json:"file_priorities"`
	}
	if err := c.call(ctx, "core.get_torrent_status", []any{hash, []string{"files", "file_progress", "file_priorities"}}, &res); err != nil {
		return nil, err
	}
	out := make([]core.TorrentFile, 0, len(res.Files))
	for i, f := range res.Files {
		prog := 0.0
		if i < len(res.Progress) {
			prog = res.Progress[i]
		}
		prio := core.PriorityNormal
		if i < len(res.Priorities) {
			switch res.Priorities[i] {
			case 0:
				prio = core.PrioritySkip
			case 5, 7:
				prio = core.PriorityHigh
			}
		}
		out = append(out, core.TorrentFile{Index: f.Index, Path: f.Path, Size: f.Size, Progress: prog, Priority: prio})
	}
	return out, nil
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	files, err := c.GetFiles(ctx, hash)
	if err != nil {
		return err
	}
	prios := make([]int, len(files))
	for i, f := range files {
		if f.Priority == core.PrioritySkip {
			prios[i] = 0
		} else {
			prios[i] = 4
		}
	}
	val := 4
	if priority == core.PrioritySkip {
		val = 0
	} else if priority >= core.PriorityHigh {
		val = 7
	}
	for _, idx := range fileIndices {
		if idx >= 0 && idx < len(prios) {
			prios[idx] = val
		}
	}
	return c.call(ctx, "core.set_torrent_options", []any{[]string{hash}, map[string]any{"file_priorities": prios}}, nil)
}

func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	var res struct {
		Trackers []struct {
			URL  string `json:"url"`
			Tier int    `json:"tier"`
		} `json:"trackers"`
	}
	if err := c.call(ctx, "core.get_torrent_status", []any{hash, []string{"trackers"}}, &res); err != nil {
		return nil, err
	}
	out := make([]core.Tracker, 0, len(res.Trackers))
	for _, tr := range res.Trackers {
		out = append(out, core.Tracker{URL: core.RedactURL(tr.URL), Tier: tr.Tier, Status: "working"})
	}
	return out, nil
}

func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	var res struct {
		Peers []struct {
			IP       string  `json:"ip"`
			Client   string  `json:"client"`
			Country  string  `json:"country"`
			Progress float64 `json:"progress"`
			Down     int64   `json:"down_speed"`
			Up       int64   `json:"up_speed"`
		} `json:"peers"`
	}
	if err := c.call(ctx, "core.get_torrent_status", []any{hash, []string{"peers"}}, &res); err != nil {
		return nil, err
	}
	out := make([]core.Peer, 0, len(res.Peers))
	for _, p := range res.Peers {
		out = append(out, core.Peer{Address: p.IP, Client: p.Client, Country: p.Country, Progress: p.Progress, DownloadSpeed: p.Down, UploadSpeed: p.Up})
	}
	return out, nil
}

func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	return nil, core.NewUnsupportedError(core.BackendDeluge, "GetPieceStates")
}

func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	trackers := make([]map[string]any, 0, len(urls))
	for i, u := range urls {
		trackers = append(trackers, map[string]any{"url": u, "tier": i})
	}
	return c.call(ctx, "core.set_torrent_trackers", []any{hash, trackers}, nil)
}

func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "EditTracker")
}

func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "RemoveTrackers")
}

func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	return c.call(ctx, "core.move_storage", []any{hashes, location}, nil)
}

func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "RenameTorrent")
}

func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "RenameFile")
}

func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	var method string
	switch action {
	case core.QueueTop:
		method = "core.queue_top"
	case core.QueueUp:
		method = "core.queue_up"
	case core.QueueDown:
		method = "core.queue_down"
	case core.QueueBottom:
		method = "core.queue_bottom"
	default:
		return &core.AppError{Code: core.ErrCodeInvalidInput, Message: "invalid queue action"}
	}
	return c.call(ctx, method, []any{hashes}, nil)
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	opts := map[string]any{}
	if limits.DownloadLimit != nil {
		opts["max_download_speed"] = float64(*limits.DownloadLimit) / 1024.0
	}
	if limits.UploadLimit != nil {
		opts["max_upload_speed"] = float64(*limits.UploadLimit) / 1024.0
	}
	if limits.RatioLimit != nil {
		opts["stop_at_ratio"] = true
		opts["stop_ratio"] = *limits.RatioLimit
	}
	return c.call(ctx, "core.set_torrent_options", []any{hashes, opts}, nil)
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	opts := map[string]any{}
	if flags.Sequential != nil {
		opts["sequential_download"] = *flags.Sequential
	}
	if flags.FirstLastPrio != nil {
		opts["prioritize_first_last_pieces"] = *flags.FirstLastPrio
	}
	if flags.SuperSeeding != nil {
		opts["super_seeding"] = *flags.SuperSeeding
	}
	return c.call(ctx, "core.set_torrent_options", []any{hashes, opts}, nil)
}

func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	var labels []string
	if err := c.call(ctx, "label.get_labels", nil, &labels); err != nil {
		return nil, err
	}
	out := make([]core.Category, len(labels))
	for i, l := range labels {
		out[i] = core.Category{Name: l}
	}
	return out, nil
}

func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error {
	return c.call(ctx, "label.add", []any{name}, nil)
}

func (c *Client) EditCategory(ctx context.Context, name, savePath string) error {
	return c.call(ctx, "label.set_options", []any{name, map[string]any{"move_completed": savePath != "", "move_completed_path": savePath}}, nil)
}

func (c *Client) RemoveCategories(ctx context.Context, names []string) error {
	for _, n := range names {
		if err := c.call(ctx, "label.remove", []any{n}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	for _, h := range hashes {
		if err := c.call(ctx, "label.set_torrent", []any{h, category}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	return nil, core.NewUnsupportedError(core.BackendDeluge, "ListTags (use Label categories)")
}

func (c *Client) CreateTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "CreateTags")
}

func (c *Client) DeleteTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "DeleteTags")
}

func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "AddTags")
}

func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "RemoveTags")
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	var st struct {
		PayloadDownloadRate float64 `json:"payload_download_rate"`
		PayloadUploadRate   float64 `json:"payload_upload_rate"`
		TotalDownload       int64   `json:"total_download"`
		TotalUpload         int64   `json:"total_upload"`
		DHTNodes            int     `json:"dht_nodes"`
	}
	if err := c.call(ctx, "core.get_session_status", []any{[]string{
		"payload_download_rate", "payload_upload_rate", "total_download", "total_upload", "dht_nodes",
	}}, &st); err != nil {
		return nil, err
	}
	return &core.TransferStats{
		Profile:          c.opts.Profile,
		BackendKind:      core.BackendDeluge,
		BackendVersion:   "Deluge Web RPC",
		DownloadSpeed:    int64(st.PayloadDownloadRate),
		UploadSpeed:      int64(st.PayloadUploadRate),
		DownloadedTotal:  st.TotalDownload,
		UploadedTotal:    st.TotalUpload,
		DHTNodes:         st.DHTNodes,
		ConnectionStatus: "connected",
	}, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	cfg := map[string]any{}
	if limits.DownloadLimit != nil {
		cfg["max_download_speed"] = float64(*limits.DownloadLimit) / 1024.0
	}
	if limits.UploadLimit != nil {
		cfg["max_upload_speed"] = float64(*limits.UploadLimit) / 1024.0
	}
	return c.call(ctx, "core.set_config", []any{cfg}, nil)
}

func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	return false, core.NewUnsupportedError(core.BackendDeluge, "ToggleAltSpeed")
}

func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	return core.NewUnsupportedError(core.BackendDeluge, "BanPeers")
}

func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	var out map[string]any
	err := c.call(ctx, "core.get_config", nil, &out)
	return out, err
}

func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	return c.call(ctx, "core.set_config", []any{prefs}, nil)
}

func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	return nil, core.NewUnsupportedError(core.BackendDeluge, "GetLogs")
}

func normalizeDelugeState(s string) core.TorrentState {
	switch strings.ToLower(s) {
	case "downloading":
		return core.StateDownloading
	case "seeding":
		return core.StateSeeding
	case "paused":
		return core.StatePaused
	case "checking":
		return core.StateChecking
	case "queued":
		return core.StateQueuedDL
	case "moving":
		return core.StateMoving
	case "error":
		return core.StateError
	default:
		return core.StateUnknown
	}
}
