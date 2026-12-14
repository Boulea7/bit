package rqbit

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Options configures an rqbit HTTP REST API adapter.
type Options struct {
	Profile     string
	BaseURL     string
	Username    string
	Password    string
	Timeout     time.Duration
	InsecureTLS bool
}

// Client implements core.Backend and core.StreamBackend for rqbit.
type Client struct {
	opts       Options
	baseURL    string
	httpClient *http.Client
}

// New constructs an rqbit HTTP REST client.
func New(opts Options) (*Client, error) {
	if strings.TrimSpace(opts.BaseURL) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "rqbit url is required"}
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 20 * time.Second
	}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	if opts.InsecureTLS {
		transport.TLSClientConfig = &tls.Config{InsecureSkipVerify: true}
	}
	return &Client{
		opts:       opts,
		baseURL:    strings.TrimRight(opts.BaseURL, "/"),
		httpClient: &http.Client{Timeout: opts.Timeout, Transport: transport},
	}, nil
}

func (c *Client) Name() string           { return c.opts.Profile }
func (c *Client) Kind() core.BackendKind { return core.BackendRqbit }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted:   false,
		NativeStreaming: true,
		FilePriority:    true,
		Sequential:      true,
	}
}

func (c *Client) do(ctx context.Context, method, path string, body io.Reader, contentType string, out any) error {
	req, err := http.NewRequestWithContext(ctx, method, c.baseURL+path, body)
	if err != nil {
		return err
	}
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	if c.opts.Username != "" {
		req.SetBasicAuth(c.opts.Username, c.opts.Password)
	}
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return err
	}
	raw, err := io.ReadAll(resp.Body)
	resp.Body.Close()
	if err != nil {
		return err
	}
	if resp.StatusCode == http.StatusNotFound {
		return core.NewNotFoundError("rqbit resource", path)
	}
	if resp.StatusCode >= 400 {
		return &core.AppError{Code: core.ErrCodeBackendError, Message: fmt.Sprintf("rqbit HTTP %d: %s", resp.StatusCode, strings.TrimSpace(string(raw)))}
	}
	if out != nil && len(raw) > 0 {
		return json.Unmarshal(raw, out)
	}
	return nil
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

type rqbitListEntry struct {
	ID        int    `json:"id"`
	InfoHash  string `json:"info_hash"`
	Name      string `json:"name"`
	OutputDir string `json:"output_folder"`
}

type rqbitStats struct {
	State         string `json:"state"`
	ProgressBytes int64  `json:"progress_bytes"`
	UploadedBytes int64  `json:"uploaded_bytes"`
	TotalBytes    int64  `json:"total_bytes"`
	Finished      bool   `json:"finished"`
	Error         string `json:"error"`
	Live          *struct {
		DownloadSpeed struct {
			Mbps float64 `json:"mbps"`
		} `json:"download_speed"`
		UploadSpeed struct {
			Mbps float64 `json:"mbps"`
		} `json:"upload_speed"`
		Snapshot struct {
			PeerStats struct {
				Live int `json:"live"`
			} `json:"peer_stats"`
		} `json:"snapshot"`
	} `json:"live"`
}

func (c *Client) listRaw(ctx context.Context) ([]rqbitListEntry, error) {
	var resp struct {
		Torrents []rqbitListEntry `json:"torrents"`
	}
	if err := c.do(ctx, http.MethodGet, "/torrents", nil, "", &resp); err != nil {
		return nil, err
	}
	return resp.Torrents, nil
}

func (c *Client) resolveID(ctx context.Context, hashOrID string) (string, error) {
	if _, err := strconv.Atoi(hashOrID); err == nil {
		return hashOrID, nil
	}
	entries, err := c.listRaw(ctx)
	if err != nil {
		return "", err
	}
	target := strings.ToLower(hashOrID)
	for _, e := range entries {
		if strings.EqualFold(e.InfoHash, target) || strings.HasPrefix(strings.ToLower(e.InfoHash), target) {
			return strconv.Itoa(e.ID), nil
		}
	}
	return "", core.NewNotFoundError("torrent", hashOrID)
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	entries, err := c.listRaw(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]core.Torrent, 0, len(entries))
	for _, e := range entries {
		var st rqbitStats
		_ = c.do(ctx, http.MethodGet, fmt.Sprintf("/torrents/%d/stats/v1", e.ID), nil, "", &st)
		prog := 0.0
		if st.TotalBytes > 0 {
			prog = float64(st.ProgressBytes) / float64(st.TotalBytes)
		}
		var dlBps, upBps int64
		var peers int
		if st.Live != nil {
			// rqbit reports speed in MiB/s under mbps field in stats/v1.
			dlBps = int64(st.Live.DownloadSpeed.Mbps * 1024 * 1024)
			upBps = int64(st.Live.UploadSpeed.Mbps * 1024 * 1024)
			peers = st.Live.Snapshot.PeerStats.Live
		}
		state := core.StateDownloading
		switch strings.ToLower(st.State) {
		case "paused":
			state = core.StatePaused
		case "error":
			state = core.StateError
		case "initializing":
			state = core.StateChecking
		case "live":
			if st.Finished {
				state = core.StateSeeding
			}
		}
		ratio := 0.0
		if st.ProgressBytes > 0 {
			ratio = float64(st.UploadedBytes) / float64(st.ProgressBytes)
		}
		t := core.Torrent{
			Profile:       c.opts.Profile,
			BackendKind:   core.BackendRqbit,
			Hash:          strings.ToLower(e.InfoHash),
			Name:          e.Name,
			State:         state,
			RawState:      st.State,
			Progress:      prog,
			Size:          st.TotalBytes,
			TotalSize:     st.TotalBytes,
			Downloaded:    st.ProgressBytes,
			Uploaded:      st.UploadedBytes,
			DownloadSpeed: dlBps,
			UploadSpeed:   upBps,
			Ratio:         ratio,
			NumSeeds:      peers,
			SavePath:      e.OutputDir,
			Sequential:    true,
			Error:         st.Error,
		}
		if f.Query != "" && !strings.Contains(strings.ToLower(t.Name), strings.ToLower(f.Query)) {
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
	items, err := c.ListTorrents(ctx, core.ListFilter{})
	if err != nil {
		return nil, err
	}
	for _, it := range items {
		if strings.EqualFold(it.Hash, hash) {
			return &it, nil
		}
	}
	return nil, core.NewNotFoundError("torrent", hash)
}

func (c *Client) AddTorrent(ctx context.Context, opts core.AddOptions) (*core.AddResult, error) {
	q := url.Values{"overwrite": {"true"}}
	if opts.Paused {
		q.Set("paused", "true")
	}
	if opts.SavePath != "" {
		q.Set("output_folder", opts.SavePath)
	}
	rawBytes := opts.TorrentBytes
	if len(rawBytes) == 0 && opts.Source != "" && !strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?") &&
		!strings.HasPrefix(strings.ToLower(opts.Source), "http://") && !strings.HasPrefix(strings.ToLower(opts.Source), "https://") {
		if b, err := os.ReadFile(opts.Source); err == nil {
			rawBytes = b
		}
	}
	var body io.Reader
	var ct string
	if len(rawBytes) > 0 {
		body = bytes.NewReader(rawBytes)
		ct = "application/x-bittorrent"
	} else if opts.Source != "" {
		body = strings.NewReader(opts.Source)
		ct = "text/plain"
	} else {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "source or torrent bytes required"}
	}

	var resp struct {
		ID      int `json:"id"`
		Details struct {
			InfoHash string `json:"info_hash"`
			Name     string `json:"name"`
		} `json:"details"`
	}
	if err := c.do(ctx, http.MethodPost, "/torrents?"+q.Encode(), body, ct, &resp); err != nil {
		return nil, err
	}
	return &core.AddResult{
		Profile:     c.opts.Profile,
		BackendKind: core.BackendRqbit,
		Hash:        strings.ToLower(resp.Details.InfoHash),
		Name:        resp.Details.Name,
	}, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		id, err := c.resolveID(ctx, h)
		if err != nil {
			return err
		}
		if err := c.do(ctx, http.MethodPost, "/torrents/"+id+"/start", nil, "", nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		id, err := c.resolveID(ctx, h)
		if err != nil {
			return err
		}
		if err := c.do(ctx, http.MethodPost, "/torrents/"+id+"/pause", nil, "", nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	suffix := "/forget"
	if deleteFiles {
		suffix = "/delete"
	}
	for _, h := range hashes {
		id, err := c.resolveID(ctx, h)
		if err != nil {
			return err
		}
		if err := c.do(ctx, http.MethodPost, "/torrents/"+id+suffix, nil, "", nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "RecheckTorrents")
}

func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "ReannounceTorrents")
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	id, err := c.resolveID(ctx, hash)
	if err != nil {
		return nil, err
	}
	var resp struct {
		Files []struct {
			Name     string `json:"name"`
			Length   int64  `json:"length"`
			Included bool   `json:"included"`
		} `json:"files"`
	}
	if err := c.do(ctx, http.MethodGet, "/torrents/"+id, nil, "", &resp); err != nil {
		return nil, err
	}
	out := make([]core.TorrentFile, 0, len(resp.Files))
	for i, f := range resp.Files {
		prio := core.PriorityNormal
		if !f.Included {
			prio = core.PrioritySkip
		}
		out = append(out, core.TorrentFile{Index: i, Path: f.Name, Size: f.Length, Priority: prio})
	}
	return out, nil
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	id, err := c.resolveID(ctx, hash)
	if err != nil {
		return err
	}
	files, err := c.GetFiles(ctx, hash)
	if err != nil {
		return err
	}
	changeSet := make(map[int]bool, len(fileIndices))
	for _, idx := range fileIndices {
		changeSet[idx] = true
	}
	included := make([]int, 0, len(files))
	for _, f := range files {
		want := f.Priority != core.PrioritySkip
		if changeSet[f.Index] {
			want = priority != core.PrioritySkip
		}
		if want {
			included = append(included, f.Index)
		}
	}
	payload, _ := json.Marshal(map[string]any{"only_files": included})
	return c.do(ctx, http.MethodPost, "/torrents/"+id+"/update_only_files", bytes.NewReader(payload), "application/json", nil)
}

func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	return []core.Tracker{}, nil
}

func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	return nil, core.NewUnsupportedError(core.BackendRqbit, "GetPeers")
}

func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	return nil, core.NewUnsupportedError(core.BackendRqbit, "GetPieceStates")
}

func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "AddTrackers")
}

func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "EditTracker")
}

func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "RemoveTrackers")
}

func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetLocation")
}

func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "RenameTorrent")
}

func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "RenameFile")
}

func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetQueuePriority")
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetTorrentLimits")
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetTorrentFlags")
}

func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	return nil, core.NewUnsupportedError(core.BackendRqbit, "ListCategories")
}
func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "CreateCategory")
}
func (c *Client) EditCategory(ctx context.Context, name, savePath string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "EditCategory")
}
func (c *Client) RemoveCategories(ctx context.Context, names []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "RemoveCategories")
}
func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetCategory")
}

func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	return nil, core.NewUnsupportedError(core.BackendRqbit, "ListTags")
}
func (c *Client) CreateTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "CreateTags")
}
func (c *Client) DeleteTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "DeleteTags")
}
func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "AddTags")
}
func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "RemoveTags")
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	items, err := c.ListTorrents(ctx, core.ListFilter{})
	if err != nil {
		return nil, err
	}
	var dl, up, dlTot, upTot int64
	active := 0
	for _, it := range items {
		dl += it.DownloadSpeed
		up += it.UploadSpeed
		dlTot += it.Downloaded
		upTot += it.Uploaded
		if it.State != core.StatePaused && it.State != core.StateStopped {
			active++
		}
	}
	return &core.TransferStats{
		Profile:          c.opts.Profile,
		BackendKind:      core.BackendRqbit,
		BackendVersion:   "rqbit HTTP API",
		DownloadSpeed:    dl,
		UploadSpeed:      up,
		DownloadedTotal:  dlTot,
		UploadedTotal:    upTot,
		ConnectionStatus: "connected",
		ActiveTorrents:   active,
		TotalTorrents:    len(items),
	}, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetGlobalLimits")
}
func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	return false, core.NewUnsupportedError(core.BackendRqbit, "ToggleAltSpeed")
}
func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	return core.NewUnsupportedError(core.BackendRqbit, "BanPeers")
}
func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	return nil, core.NewUnsupportedError(core.BackendRqbit, "GetPreferences")
}
func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	return core.NewUnsupportedError(core.BackendRqbit, "SetPreferences")
}
func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	return nil, core.NewUnsupportedError(core.BackendRqbit, "GetLogs")
}

// StreamURL returns rqbit's native HTTP streaming endpoint for a torrent file.
func (c *Client) StreamURL(ctx context.Context, hash string, fileIndex int) (string, error) {
	id, err := c.resolveID(ctx, hash)
	if err != nil {
		return "", err
	}
	return fmt.Sprintf("%s/torrents/%s/stream/%d", c.baseURL, id, fileIndex), nil
}
