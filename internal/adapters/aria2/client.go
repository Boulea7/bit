package aria2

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
	"strconv"
	"strings"
	"sync/atomic"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Options configures an aria2 JSON-RPC 2.0 adapter.
type Options struct {
	Profile     string
	BaseURL     string
	Secret      string
	Timeout     time.Duration
	InsecureTLS bool
}

// Client implements core.Backend for aria2 JSON-RPC 2.0 (/jsonrpc).
type Client struct {
	opts       Options
	endpoint   string
	httpClient *http.Client
	reqID      atomic.Int64
}

// New constructs an aria2 JSON-RPC client.
func New(opts Options) (*Client, error) {
	if strings.TrimSpace(opts.BaseURL) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "aria2 rpc url is required"}
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 20 * time.Second
	}
	ep := strings.TrimRight(opts.BaseURL, "/")
	if !strings.HasSuffix(ep, "/jsonrpc") {
		ep += "/jsonrpc"
	}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	if opts.InsecureTLS {
		transport.TLSClientConfig = &tls.Config{InsecureSkipVerify: true}
	}
	return &Client{
		opts:       opts,
		endpoint:   ep,
		httpClient: &http.Client{Timeout: opts.Timeout, Transport: transport},
	}, nil
}

func (c *Client) Name() string           { return c.opts.Profile }
func (c *Client) Kind() core.BackendKind { return core.BackendAria2 }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted:    false,
		GlobalLimits:     true,
		PerTorrentLimits: true,
		Preferences:      true,
	}
}

type rpcReq struct {
	JSONRPC string `json:"jsonrpc"`
	ID      string `json:"id"`
	Method  string `json:"method"`
	Params  []any  `json:"params"`
}

type rpcResp struct {
	Result json.RawMessage `json:"result"`
	Error  *struct {
		Code    int    `json:"code"`
		Message string `json:"message"`
	} `json:"error"`
}

func (c *Client) call(ctx context.Context, method string, params []any, out any) error {
	fullParams := make([]any, 0, len(params)+1)
	if c.opts.Secret != "" {
		fullParams = append(fullParams, "token:"+c.opts.Secret)
	}
	fullParams = append(fullParams, params...)

	body, err := json.Marshal(rpcReq{
		JSONRPC: "2.0",
		ID:      strconv.FormatInt(c.reqID.Add(1), 10),
		Method:  method,
		Params:  fullParams,
	})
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
		return &core.AppError{Code: core.ErrCodeBackendError, Message: fmt.Sprintf("aria2 HTTP %d", resp.StatusCode)}
	}
	var dec rpcResp
	if err := json.Unmarshal(raw, &dec); err != nil {
		return err
	}
	if dec.Error != nil {
		code := core.ErrCodeBackendError
		if strings.Contains(strings.ToLower(dec.Error.Message), "unauthorized") {
			code = core.ErrCodeAuthFailed
		}
		return &core.AppError{Code: code, Message: "aria2 RPC error: " + dec.Error.Message}
	}
	if out != nil && len(dec.Result) > 0 {
		return json.Unmarshal(dec.Result, out)
	}
	return nil
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

type aria2Status struct {
	GID             string `json:"gid"`
	Status          string `json:"status"`
	TotalLength     string `json:"totalLength"`
	CompletedLength string `json:"completedLength"`
	UploadLength    string `json:"uploadLength"`
	DownloadSpeed   string `json:"downloadSpeed"`
	UploadSpeed     string `json:"uploadSpeed"`
	InfoHash        string `json:"infoHash"`
	NumSeeders      string `json:"numSeeders"`
	Dir             string `json:"dir"`
	ErrorMessage    string `json:"errorMessage"`
	BitTorrent      *struct {
		Info *struct {
			Name string `json:"name"`
		} `json:"info"`
	} `json:"bittorrent"`
	Files []struct {
		Index           string `json:"index"`
		Path            string `json:"path"`
		Length          string `json:"length"`
		CompletedLength string `json:"completedLength"`
		Selected        string `json:"selected"`
	} `json:"files"`
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	var active, waiting, stopped []aria2Status
	if err := c.call(ctx, "aria2.tellActive", nil, &active); err != nil {
		return nil, err
	}
	_ = c.call(ctx, "aria2.tellWaiting", []any{0, 1000}, &waiting)
	_ = c.call(ctx, "aria2.tellStopped", []any{0, 1000}, &stopped)

	all := make([]aria2Status, 0, len(active)+len(waiting)+len(stopped))
	all = append(all, active...)
	all = append(all, waiting...)
	all = append(all, stopped...)

	out := make([]core.Torrent, 0, len(all))
	for _, st := range all {
		t := convertAria2Status(c.opts.Profile, st)
		if f.Query != "" && !strings.Contains(strings.ToLower(t.Name), strings.ToLower(f.Query)) {
			continue
		}
		if len(f.Hashes) > 0 {
			matched := false
			for _, h := range f.Hashes {
				if strings.EqualFold(t.Hash, h) || strings.EqualFold(st.GID, h) {
					matched = true
					break
				}
			}
			if !matched {
				continue
			}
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
	aOpts := map[string]any{}
	if opts.SavePath != "" {
		aOpts["dir"] = opts.SavePath
	}
	if opts.Paused {
		aOpts["pause"] = "true"
	}
	if opts.DownloadLimit > 0 {
		aOpts["max-download-limit"] = strconv.FormatInt(opts.DownloadLimit, 10)
	}
	if opts.UploadLimit > 0 {
		aOpts["max-upload-limit"] = strconv.FormatInt(opts.UploadLimit, 10)
	}

	rawBytes := opts.TorrentBytes
	if len(rawBytes) == 0 && opts.Source != "" && !strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?") &&
		!strings.HasPrefix(strings.ToLower(opts.Source), "http://") && !strings.HasPrefix(strings.ToLower(opts.Source), "https://") {
		if b, err := os.ReadFile(opts.Source); err == nil {
			rawBytes = b
		}
	}

	var gid string
	if len(rawBytes) > 0 {
		if err := c.call(ctx, "aria2.addTorrent", []any{base64.StdEncoding.EncodeToString(rawBytes), []string{}, aOpts}, &gid); err != nil {
			return nil, err
		}
	} else if opts.Source != "" {
		if err := c.call(ctx, "aria2.addUri", []any{[]string{opts.Source}, aOpts}, &gid); err != nil {
			return nil, err
		}
	} else {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "source or torrent bytes required"}
	}
	return &core.AddResult{Profile: c.opts.Profile, BackendKind: core.BackendAria2, Hash: gid}, nil
}

func (c *Client) resolveGID(ctx context.Context, hashOrGID string) (string, error) {
	var active, waiting, stopped []aria2Status
	_ = c.call(ctx, "aria2.tellActive", nil, &active)
	_ = c.call(ctx, "aria2.tellWaiting", []any{0, 1000}, &waiting)
	_ = c.call(ctx, "aria2.tellStopped", []any{0, 1000}, &stopped)
	for _, list := range [][]aria2Status{active, waiting, stopped} {
		for _, s := range list {
			if strings.EqualFold(s.GID, hashOrGID) || (s.InfoHash != "" && strings.EqualFold(s.InfoHash, hashOrGID)) {
				return s.GID, nil
			}
		}
	}
	return hashOrGID, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		gid, _ := c.resolveGID(ctx, h)
		if err := c.call(ctx, "aria2.unpause", []any{gid}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		gid, _ := c.resolveGID(ctx, h)
		if err := c.call(ctx, "aria2.pause", []any{gid}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	for _, h := range hashes {
		gid, _ := c.resolveGID(ctx, h)
		if err := c.call(ctx, "aria2.forceRemove", []any{gid}, nil); err != nil {
			_ = c.call(ctx, "aria2.removeDownloadResult", []any{gid}, nil)
		}
	}
	return nil
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "RecheckTorrents")
}
func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "ReannounceTorrents")
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	gid, _ := c.resolveGID(ctx, hash)
	var st aria2Status
	if err := c.call(ctx, "aria2.tellStatus", []any{gid}, &st); err != nil {
		return nil, err
	}
	out := make([]core.TorrentFile, 0, len(st.Files))
	for i, f := range st.Files {
		sz, _ := strconv.ParseInt(f.Length, 10, 64)
		done, _ := strconv.ParseInt(f.CompletedLength, 10, 64)
		prog := 0.0
		if sz > 0 {
			prog = float64(done) / float64(sz)
		}
		prio := core.PriorityNormal
		if f.Selected == "false" {
			prio = core.PrioritySkip
		}
		out = append(out, core.TorrentFile{Index: i, Path: f.Path, Size: sz, Progress: prog, Priority: prio})
	}
	return out, nil
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	return core.NewUnsupportedError(core.BackendAria2, "SetFilePriority")
}
func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	return []core.Tracker{}, nil
}
func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	return nil, core.NewUnsupportedError(core.BackendAria2, "GetPeers")
}
func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	return nil, core.NewUnsupportedError(core.BackendAria2, "GetPieceStates")
}
func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "AddTrackers")
}
func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	return core.NewUnsupportedError(core.BackendAria2, "EditTracker")
}
func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "RemoveTrackers")
}
func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	return core.NewUnsupportedError(core.BackendAria2, "SetLocation")
}
func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	return core.NewUnsupportedError(core.BackendAria2, "RenameTorrent")
}
func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return core.NewUnsupportedError(core.BackendAria2, "RenameFile")
}
func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	return core.NewUnsupportedError(core.BackendAria2, "SetQueuePriority")
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	opts := map[string]any{}
	if limits.DownloadLimit != nil {
		opts["max-download-limit"] = strconv.FormatInt(*limits.DownloadLimit, 10)
	}
	if limits.UploadLimit != nil {
		opts["max-upload-limit"] = strconv.FormatInt(*limits.UploadLimit, 10)
	}
	for _, h := range hashes {
		gid, _ := c.resolveGID(ctx, h)
		if err := c.call(ctx, "aria2.changeOption", []any{gid, opts}, nil); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	return core.NewUnsupportedError(core.BackendAria2, "SetTorrentFlags")
}
func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	return nil, core.NewUnsupportedError(core.BackendAria2, "ListCategories")
}
func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error {
	return core.NewUnsupportedError(core.BackendAria2, "CreateCategory")
}
func (c *Client) EditCategory(ctx context.Context, name, savePath string) error {
	return core.NewUnsupportedError(core.BackendAria2, "EditCategory")
}
func (c *Client) RemoveCategories(ctx context.Context, names []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "RemoveCategories")
}
func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	return core.NewUnsupportedError(core.BackendAria2, "SetCategory")
}
func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	return nil, core.NewUnsupportedError(core.BackendAria2, "ListTags")
}
func (c *Client) CreateTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "CreateTags")
}
func (c *Client) DeleteTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "DeleteTags")
}
func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "AddTags")
}
func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "RemoveTags")
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	var gs struct {
		DownloadSpeed string `json:"downloadSpeed"`
		UploadSpeed   string `json:"uploadSpeed"`
		NumActive     string `json:"numActive"`
		NumWaiting    string `json:"numWaiting"`
		NumStopped    string `json:"numStopped"`
	}
	if err := c.call(ctx, "aria2.getGlobalStat", nil, &gs); err != nil {
		return nil, err
	}
	var ver struct {
		Version string `json:"version"`
	}
	_ = c.call(ctx, "aria2.getVersion", nil, &ver)

	dl, _ := strconv.ParseInt(gs.DownloadSpeed, 10, 64)
	up, _ := strconv.ParseInt(gs.UploadSpeed, 10, 64)
	act, _ := strconv.Atoi(gs.NumActive)
	wait, _ := strconv.Atoi(gs.NumWaiting)
	stop, _ := strconv.Atoi(gs.NumStopped)
	return &core.TransferStats{
		Profile:          c.opts.Profile,
		BackendKind:      core.BackendAria2,
		BackendVersion:   "aria2 " + ver.Version,
		DownloadSpeed:    dl,
		UploadSpeed:      up,
		ConnectionStatus: "connected",
		ActiveTorrents:   act,
		TotalTorrents:    act + wait + stop,
	}, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	opts := map[string]any{}
	if limits.DownloadLimit != nil {
		opts["max-overall-download-limit"] = strconv.FormatInt(*limits.DownloadLimit, 10)
	}
	if limits.UploadLimit != nil {
		opts["max-overall-upload-limit"] = strconv.FormatInt(*limits.UploadLimit, 10)
	}
	return c.call(ctx, "aria2.changeGlobalOption", []any{opts}, nil)
}

func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	return false, core.NewUnsupportedError(core.BackendAria2, "ToggleAltSpeed")
}
func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	return core.NewUnsupportedError(core.BackendAria2, "BanPeers")
}
func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	var out map[string]any
	err := c.call(ctx, "aria2.getGlobalOption", nil, &out)
	return out, err
}
func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	return c.call(ctx, "aria2.changeGlobalOption", []any{prefs}, nil)
}
func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	return nil, core.NewUnsupportedError(core.BackendAria2, "GetLogs")
}

func convertAria2Status(profile string, st aria2Status) core.Torrent {
	total, _ := strconv.ParseInt(st.TotalLength, 10, 64)
	done, _ := strconv.ParseInt(st.CompletedLength, 10, 64)
	up, _ := strconv.ParseInt(st.UploadLength, 10, 64)
	dlSpd, _ := strconv.ParseInt(st.DownloadSpeed, 10, 64)
	upSpd, _ := strconv.ParseInt(st.UploadSpeed, 10, 64)
	seeds, _ := strconv.Atoi(st.NumSeeders)

	prog := 0.0
	if total > 0 {
		prog = float64(done) / float64(total)
	}
	ratio := 0.0
	if done > 0 {
		ratio = float64(up) / float64(done)
	}

	name := st.GID
	if st.BitTorrent != nil && st.BitTorrent.Info != nil && st.BitTorrent.Info.Name != "" {
		name = st.BitTorrent.Info.Name
	} else if len(st.Files) > 0 && st.Files[0].Path != "" {
		name = st.Files[0].Path
	}

	hash := strings.ToLower(st.InfoHash)
	if hash == "" {
		hash = st.GID
	}

	state := core.StateUnknown
	switch st.Status {
	case "active":
		if total > 0 && done >= total {
			state = core.StateSeeding
		} else {
			state = core.StateDownloading
		}
	case "waiting":
		state = core.StateQueuedDL
	case "paused":
		state = core.StatePaused
	case "complete":
		state = core.StateSeeding
	case "error":
		state = core.StateError
	case "removed":
		state = core.StateStopped
	}

	return core.Torrent{
		Profile:       profile,
		BackendKind:   core.BackendAria2,
		Hash:          hash,
		Name:          name,
		State:         state,
		RawState:      st.Status,
		Progress:      prog,
		Size:          total,
		TotalSize:     total,
		Downloaded:    done,
		Uploaded:      up,
		DownloadSpeed: dlSpd,
		UploadSpeed:   upSpd,
		Ratio:         ratio,
		NumSeeds:      seeds,
		SavePath:      st.Dir,
		Error:         st.ErrorMessage,
	}
}
