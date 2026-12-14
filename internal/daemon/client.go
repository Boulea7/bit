package daemon

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Client talks to a running `bit daemon` instance and implements core.Backend + core.StreamBackend.
type Client struct {
	profile    string
	baseURL    string
	authToken  string
	httpClient *http.Client
}

// NewClient constructs a daemon HTTP client.
func NewClient(profile, baseURL, authToken string, timeout time.Duration) *Client {
	if timeout <= 0 {
		timeout = 20 * time.Second
	}
	if baseURL == "" {
		baseURL = "http://127.0.0.1:19090"
	}
	return &Client{
		profile:    profile,
		baseURL:    strings.TrimRight(baseURL, "/"),
		authToken:  authToken,
		httpClient: &http.Client{Timeout: timeout},
	}
}

func (c *Client) Name() string           { return c.profile }
func (c *Client) Kind() core.BackendKind { return core.BackendNative }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted:     false,
		NativeStreaming:   true,
		FilePriority:      true,
		Sequential:        true,
		FirstLastPrio:     true,
		ForceStart:        true,
		SuperSeeding:      true,
		Categories:        true,
		Tags:              true,
		AutoTMM:           true,
		QueuePriority:     true,
		PerTorrentLimits:  true,
		ShareLimits:       true,
		GlobalLimits:      true,
		AltSpeed:          true,
		TrackerManagement: true,
		PeersInspect:      true,
		PieceStates:       true,
		MoveLocation:      true,
		Rename:            true,
		Recheck:           true,
		Reannounce:        true,
		Preferences:       true,
		Logs:              true,
	}
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	q := url.Values{}
	if f.State != "" {
		q.Set("state", f.State)
	}
	if f.Category != "" {
		q.Set("category", f.Category)
	}
	if f.Tag != "" {
		q.Set("tag", f.Tag)
	}
	if f.Query != "" {
		q.Set("query", f.Query)
	}
	if f.Sort != "" {
		q.Set("sort", f.Sort)
	}
	if f.Reverse {
		q.Set("reverse", "true")
	}
	if f.Limit > 0 {
		q.Set("limit", strconv.Itoa(f.Limit))
	}
	if f.Offset > 0 {
		q.Set("offset", strconv.Itoa(f.Offset))
	}
	if len(f.Hashes) > 0 {
		q.Set("hashes", strings.Join(f.Hashes, ","))
	}
	path := "/api/v1/torrents"
	if encoded := q.Encode(); encoded != "" {
		path += "?" + encoded
	}
	var out []core.Torrent
	if err := c.doJSON(ctx, http.MethodGet, path, nil, &out); err != nil {
		return nil, err
	}
	for i := range out {
		out[i].Profile = c.profile
	}
	return out, nil
}

func (c *Client) GetTorrent(ctx context.Context, hash string) (*core.Torrent, error) {
	var out core.Torrent
	if err := c.doJSON(ctx, http.MethodGet, "/api/v1/torrents/"+url.PathEscape(hash), nil, &out); err != nil {
		return nil, err
	}
	out.Profile = c.profile
	return &out, nil
}

func (c *Client) AddTorrent(ctx context.Context, opts core.AddOptions) (*core.AddResult, error) {
	payload := addPayload{AddOptions: opts}
	if len(opts.TorrentBytes) > 0 {
		payload.TorrentBase64 = base64.StdEncoding.EncodeToString(opts.TorrentBytes)
	}
	var out core.AddResult
	if err := c.doJSON(ctx, http.MethodPost, "/api/v1/torrents", payload, &out); err != nil {
		return nil, err
	}
	out.Profile = c.profile
	return &out, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	return c.doAction(ctx, actionRequest{Op: "start", Hashes: hashes})
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	return c.doAction(ctx, actionRequest{Op: "stop", Hashes: hashes})
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	return c.doAction(ctx, actionRequest{Op: "remove", Hashes: hashes, DeleteFiles: deleteFiles})
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	return c.doAction(ctx, actionRequest{Op: "recheck", Hashes: hashes})
}

func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	return c.doAction(ctx, actionRequest{Op: "reannounce", Hashes: hashes})
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	var out []core.TorrentFile
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/torrents/"+url.PathEscape(hash)+"/files", nil, &out)
	return out, err
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	return c.doAction(ctx, actionRequest{Op: "file_prio", Hash: hash, FileIndices: fileIndices, Priority: priority})
}

func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	var out []core.Tracker
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/torrents/"+url.PathEscape(hash)+"/trackers", nil, &out)
	return out, err
}

func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	var out []core.Peer
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/torrents/"+url.PathEscape(hash)+"/peers", nil, &out)
	return out, err
}

func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	var out []int
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/torrents/"+url.PathEscape(hash)+"/pieces", nil, &out)
	return out, err
}

func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	return c.doAction(ctx, actionRequest{Op: "add_trackers", Hash: hash, URLs: urls})
}

func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	return c.doAction(ctx, actionRequest{Op: "edit_tracker", Hash: hash, OrigURL: origURL, NewURL: newURL})
}

func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	return c.doAction(ctx, actionRequest{Op: "remove_trackers", Hash: hash, URLs: urls})
}

func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	return c.doAction(ctx, actionRequest{Op: "location", Hashes: hashes, Location: location})
}

func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	return c.doAction(ctx, actionRequest{Op: "rename", Hash: hash, Name: name})
}

func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return c.doAction(ctx, actionRequest{Op: "rename_file", Hash: hash, OldPath: oldPath, NewPath: newPath})
}

func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	return c.doAction(ctx, actionRequest{Op: "queue", Hashes: hashes, Queue: action})
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	return c.doAction(ctx, actionRequest{Op: "limits", Hashes: hashes, Limits: limits})
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	return c.doAction(ctx, actionRequest{Op: "flags", Hashes: hashes, Flags: flags})
}

func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	var out []core.Category
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/categories", nil, &out)
	return out, err
}

func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/categories", map[string]any{
		"action":    "create",
		"name":      name,
		"save_path": savePath,
	}, nil)
}

func (c *Client) EditCategory(ctx context.Context, name, savePath string) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/categories", map[string]any{
		"action":    "edit",
		"name":      name,
		"save_path": savePath,
	}, nil)
}

func (c *Client) RemoveCategories(ctx context.Context, names []string) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/categories", map[string]any{
		"action": "remove",
		"names":  names,
	}, nil)
}

func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	return c.doAction(ctx, actionRequest{Op: "set_category", Hashes: hashes, Category: category})
}

func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	var out []string
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/tags", nil, &out)
	return out, err
}

func (c *Client) CreateTags(ctx context.Context, tags []string) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/tags", map[string]any{"action": "create", "tags": tags}, nil)
}

func (c *Client) DeleteTags(ctx context.Context, tags []string) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/tags", map[string]any{"action": "delete", "tags": tags}, nil)
}

func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	return c.doAction(ctx, actionRequest{Op: "add_tags", Hashes: hashes, Tags: tags})
}

func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	return c.doAction(ctx, actionRequest{Op: "remove_tags", Hashes: hashes, Tags: tags})
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	var out core.TransferStats
	if err := c.doJSON(ctx, http.MethodGet, "/api/v1/stats", nil, &out); err != nil {
		return nil, err
	}
	out.Profile = c.profile
	return &out, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/limits", limits, nil)
}

func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	var res struct {
		Enabled bool `json:"alt_speed_enabled"`
	}
	err := c.doJSON(ctx, http.MethodPost, "/api/v1/alt-speed", nil, &res)
	return res.Enabled, err
}

func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/ban-peers", map[string]any{"peers": peers}, nil)
}

func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	var out map[string]any
	err := c.doJSON(ctx, http.MethodGet, "/api/v1/preferences", nil, &out)
	return out, err
}

func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/preferences", prefs, nil)
}

func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	var out []core.LogEntry
	path := "/api/v1/logs"
	if limit > 0 {
		path += "?limit=" + strconv.Itoa(limit)
	}
	err := c.doJSON(ctx, http.MethodGet, path, nil, &out)
	return out, err
}

func (c *Client) StreamURL(ctx context.Context, hash string, fileIndex int) (string, error) {
	return fmt.Sprintf("%s/api/v1/stream/%s/%d", c.baseURL, url.PathEscape(strings.ToLower(hash)), fileIndex), nil
}

func (c *Client) doAction(ctx context.Context, req actionRequest) error {
	return c.doJSON(ctx, http.MethodPost, "/api/v1/torrents/action", req, nil)
}

func (c *Client) doJSON(ctx context.Context, method, path string, body any, out any) error {
	var reader io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			return err
		}
		reader = bytes.NewReader(b)
	}
	req, err := http.NewRequestWithContext(ctx, method, c.baseURL+path, reader)
	if err != nil {
		return err
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if c.authToken != "" {
		req.Header.Set("Authorization", "Bearer "+c.authToken)
	}
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return &core.AppError{
			Code:    core.ErrCodeDaemonUnreachable,
			Message: fmt.Sprintf("cannot reach bit daemon at %s", c.baseURL),
			Hint:    "start the local daemon with `bit daemon` or target an external backend with `--profile <name>`",
			Cause:   err,
		}
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		raw, _ := io.ReadAll(resp.Body)
		var appErr core.AppError
		if json.Unmarshal(raw, &appErr) == nil && appErr.Code != "" {
			return &appErr
		}
		return &core.AppError{
			Code:    core.ErrCodeBackendError,
			Message: fmt.Sprintf("daemon HTTP %d: %s", resp.StatusCode, strings.TrimSpace(string(raw))),
		}
	}
	if out == nil {
		return nil
	}
	return json.NewDecoder(resp.Body).Decode(out)
}
