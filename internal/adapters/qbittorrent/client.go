package qbittorrent

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Options configures a qBittorrent WebUI API v2 adapter.
type Options struct {
	Profile     string
	BaseURL     string
	Username    string
	Password    string
	BearerToken string
	Timeout     time.Duration
	InsecureTLS bool
}

// Client implements core.Backend, core.RemoteSearchBackend, and core.RemoteRSSBackend for qBittorrent v4 & v5.
type Client struct {
	opts       Options
	baseURL    string
	httpClient *http.Client

	mu            sync.Mutex
	loggedIn      bool
	appVersion    string
	webAPIVersion string
	useV5StopAPI  bool
}

// New constructs a qBittorrent WebUI API v2 client.
func New(opts Options) (*Client, error) {
	if strings.TrimSpace(opts.BaseURL) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "qbittorrent url is required"}
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 20 * time.Second
	}
	jar, _ := cookiejar.New(nil)
	transport := http.DefaultTransport.(*http.Transport).Clone()
	if opts.InsecureTLS {
		transport.TLSClientConfig = &tls.Config{InsecureSkipVerify: true}
	}
	return &Client{
		opts:    opts,
		baseURL: strings.TrimRight(opts.BaseURL, "/"),
		httpClient: &http.Client{
			Jar:       jar,
			Timeout:   opts.Timeout,
			Transport: transport,
		},
	}, nil
}

func (c *Client) Name() string           { return c.opts.Profile }
func (c *Client) Kind() core.BackendKind { return core.BackendQBittorrent }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted:     true,
		NativeStreaming:   false,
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
		RSS:               true,
		SearchPlugins:     true,
	}
}

func (c *Client) ensureAuth(ctx context.Context) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.loggedIn {
		return nil
	}
	if c.opts.BearerToken == "" && c.opts.Username != "" {
		form := url.Values{}
		form.Set("username", c.opts.Username)
		form.Set("password", c.opts.Password)
		req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.baseURL+"/api/v2/auth/login", strings.NewReader(form.Encode()))
		if err != nil {
			return err
		}
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		req.Header.Set("Referer", c.baseURL)
		resp, err := c.httpClient.Do(req)
		if err != nil {
			return err
		}
		body, _ := io.ReadAll(resp.Body)
		resp.Body.Close()
		if resp.StatusCode != http.StatusOK || strings.TrimSpace(string(body)) != "Ok." {
			return &core.AppError{
				Code:    core.ErrCodeAuthFailed,
				Message: fmt.Sprintf("qBittorrent login failed (HTTP %d): %s", resp.StatusCode, strings.TrimSpace(string(body))),
			}
		}
	}
	c.loggedIn = true
	c.detectVersionLocked(ctx)
	return nil
}

func (c *Client) detectVersionLocked(ctx context.Context) {
	if body, err := c.rawRequest(ctx, http.MethodGet, "/api/v2/app/version", nil, ""); err == nil {
		c.appVersion = strings.TrimSpace(string(body))
	}
	if body, err := c.rawRequest(ctx, http.MethodGet, "/api/v2/app/webApiVersion", nil, ""); err == nil {
		c.webAPIVersion = strings.TrimSpace(string(body))
		c.useV5StopAPI = isAtLeastVersion(c.webAPIVersion, 2, 11, 0)
	}
}

func (c *Client) doRequest(ctx context.Context, method, path string, body io.Reader, contentType string) ([]byte, error) {
	if err := c.ensureAuth(ctx); err != nil {
		return nil, err
	}
	var cachedBody []byte
	if body != nil {
		var err error
		cachedBody, err = io.ReadAll(body)
		if err != nil {
			return nil, err
		}
	}

	makeReader := func() io.Reader {
		if len(cachedBody) == 0 {
			return nil
		}
		return bytes.NewReader(cachedBody)
	}

	data, err := c.rawRequest(ctx, method, path, makeReader(), contentType)
	if err != nil && core.IsCode(err, core.ErrCodeAuthFailed) && c.opts.BearerToken == "" {
		// Re-authenticate once when qBittorrent session cookie expires.
		c.mu.Lock()
		c.loggedIn = false
		c.mu.Unlock()
		if authErr := c.ensureAuth(ctx); authErr != nil {
			return nil, authErr
		}
		return c.rawRequest(ctx, method, path, makeReader(), contentType)
	}
	return data, err
}

func (c *Client) rawRequest(ctx context.Context, method, path string, body io.Reader, contentType string) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, method, c.baseURL+path, body)
	if err != nil {
		return nil, err
	}
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	if c.opts.BearerToken != "" {
		req.Header.Set("Authorization", "Bearer "+c.opts.BearerToken)
	}
	req.Header.Set("Referer", c.baseURL)
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(resp.Body)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode == http.StatusForbidden || resp.StatusCode == http.StatusUnauthorized {
		return nil, &core.AppError{Code: core.ErrCodeAuthFailed, Message: "qBittorrent unauthorized or session expired"}
	}
	if resp.StatusCode == http.StatusNotFound {
		return nil, core.NewNotFoundError("qbittorrent resource", path)
	}
	if resp.StatusCode >= 400 {
		return nil, &core.AppError{
			Code:    core.ErrCodeBackendError,
			Message: fmt.Sprintf("qBittorrent %s %s failed (HTTP %d): %s", method, path, resp.StatusCode, strings.TrimSpace(string(raw))),
		}
	}
	return raw, nil
}

func (c *Client) postForm(ctx context.Context, path string, form url.Values) ([]byte, error) {
	return c.doRequest(ctx, http.MethodPost, path, strings.NewReader(form.Encode()), "application/x-www-form-urlencoded")
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

type qbTorrent struct {
	Hash             string  `json:"hash"`
	InfohashV2       string  `json:"infohash_v2"`
	Name             string  `json:"name"`
	State            string  `json:"state"`
	Progress         float64 `json:"progress"`
	Size             int64   `json:"size"`
	TotalSize        int64   `json:"total_size"`
	Downloaded       int64   `json:"downloaded"`
	Uploaded         int64   `json:"uploaded"`
	Dlspeed          int64   `json:"dlspeed"`
	Upspeed          int64   `json:"upspeed"`
	Ratio            float64 `json:"ratio"`
	ETA              int64   `json:"eta"`
	NumSeeds         int     `json:"num_seeds"`
	NumLeechs        int     `json:"num_leechs"`
	NumComplete      int     `json:"num_complete"`
	NumIncomplete    int     `json:"num_incomplete"`
	Availability     float64 `json:"availability"`
	Priority         int     `json:"priority"`
	Category         string  `json:"category"`
	Tags             string  `json:"tags"`
	SavePath         string  `json:"save_path"`
	ContentPath      string  `json:"content_path"`
	Tracker          string  `json:"tracker"`
	Private          bool    `json:"private"`
	SeqDL            bool    `json:"seq_dl"`
	FLPiecePrio      bool    `json:"f_l_piece_prio"`
	ForceStart       bool    `json:"force_start"`
	SuperSeeding     bool    `json:"super_seeding"`
	AutoTMM          bool    `json:"auto_tmm"`
	DlLimit          int64   `json:"dl_limit"`
	UpLimit          int64   `json:"up_limit"`
	RatioLimit       float64 `json:"ratio_limit"`
	SeedingTimeLimit int64   `json:"seeding_time_limit"`
	SeedingTime      int64   `json:"seeding_time"`
	AddedOn          int64   `json:"added_on"`
	CompletionOn     int64   `json:"completion_on"`
	MagnetURI        string  `json:"magnet_uri"`
	Comment          string  `json:"comment"`
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	q := url.Values{}
	if f.State != "" && !strings.EqualFold(f.State, "all") {
		q.Set("filter", mapQBFilterState(f.State))
	}
	if f.Category != "" {
		q.Set("category", f.Category)
	}
	if f.Tag != "" {
		q.Set("tag", f.Tag)
	}
	if len(f.Hashes) > 0 {
		q.Set("hashes", strings.Join(f.Hashes, "|"))
	}
	if f.Sort != "" {
		q.Set("sort", mapQBSort(f.Sort))
	}
	if f.Reverse {
		q.Set("reverse", "true")
	}
	if f.Limit > 0 && f.Query == "" {
		q.Set("limit", strconv.Itoa(f.Limit))
	}
	if f.Offset > 0 && f.Query == "" {
		q.Set("offset", strconv.Itoa(f.Offset))
	}

	endpoint := "/api/v2/torrents/info"
	if enc := q.Encode(); enc != "" {
		endpoint += "?" + enc
	}
	raw, err := c.doRequest(ctx, http.MethodGet, endpoint, nil, "")
	if err != nil {
		return nil, err
	}
	var items []qbTorrent
	if err := json.Unmarshal(raw, &items); err != nil {
		return nil, err
	}

	out := make([]core.Torrent, 0, len(items))
	queryLower := strings.ToLower(f.Query)
	for _, it := range items {
		t := convertQBTorrent(c.opts.Profile, it)
		if queryLower != "" && !strings.Contains(strings.ToLower(t.Name), queryLower) {
			continue
		}
		out = append(out, t)
	}
	if f.Query != "" {
		if f.Offset > 0 {
			if f.Offset >= len(out) {
				return []core.Torrent{}, nil
			}
			out = out[f.Offset:]
		}
		if f.Limit > 0 && f.Limit < len(out) {
			out = out[:f.Limit]
		}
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
	t := items[0]
	// Enrich private/comment/seeding_time from /properties when available.
	if raw, pErr := c.doRequest(ctx, http.MethodGet, "/api/v2/torrents/properties?hash="+url.QueryEscape(hash), nil, ""); pErr == nil {
		var props struct {
			Comment     string `json:"comment"`
			IsPrivate   bool   `json:"is_private"`
			SeedingTime int64  `json:"seeding_time"`
		}
		if json.Unmarshal(raw, &props) == nil {
			if props.IsPrivate {
				t.Private = true
			}
			if props.Comment != "" {
				t.Comment = props.Comment
			}
			if props.SeedingTime > 0 {
				t.SeedingTime = props.SeedingTime
			}
		}
	}
	return &t, nil
}

func (c *Client) AddTorrent(ctx context.Context, opts core.AddOptions) (*core.AddResult, error) {
	if err := c.ensureAuth(ctx); err != nil {
		return nil, err
	}
	var buf bytes.Buffer
	mw := multipart.NewWriter(&buf)

	rawBytes := opts.TorrentBytes
	filename := opts.Filename
	if len(rawBytes) == 0 && opts.Source != "" && !strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?") &&
		!strings.HasPrefix(strings.ToLower(opts.Source), "http://") && !strings.HasPrefix(strings.ToLower(opts.Source), "https://") {
		if b, err := os.ReadFile(opts.Source); err == nil {
			rawBytes = b
			if filename == "" {
				filename = filepath.Base(opts.Source)
			}
		}
	}

	if len(rawBytes) > 0 {
		if filename == "" {
			filename = "upload.torrent"
		}
		part, err := mw.CreateFormFile("torrents", filename)
		if err != nil {
			return nil, err
		}
		if _, err := part.Write(rawBytes); err != nil {
			return nil, err
		}
	} else if opts.Source != "" {
		_ = mw.WriteField("urls", opts.Source)
	} else {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "source or torrent bytes required"}
	}

	if opts.SavePath != "" {
		_ = mw.WriteField("savepath", opts.SavePath)
	}
	if opts.Category != "" {
		_ = mw.WriteField("category", opts.Category)
	}
	if len(opts.Tags) > 0 {
		_ = mw.WriteField("tags", strings.Join(opts.Tags, ","))
	}
	if opts.Paused {
		// Send both v5 ("stopped") and v4 ("paused") fields for cross-version compatibility.
		_ = mw.WriteField("stopped", "true")
		_ = mw.WriteField("paused", "true")
	}
	if opts.Sequential {
		_ = mw.WriteField("sequentialDownload", "true")
	}
	if opts.FirstLastPiecePrio {
		_ = mw.WriteField("firstLastPiecePrio", "true")
	}
	if opts.SkipChecking {
		_ = mw.WriteField("skip_checking", "true")
	}
	if opts.AutoTMM != nil {
		_ = mw.WriteField("autoTMM", strconv.FormatBool(*opts.AutoTMM))
	}
	if opts.ContentLayout != "" {
		_ = mw.WriteField("contentLayout", opts.ContentLayout)
	}
	if opts.DownloadLimit > 0 {
		_ = mw.WriteField("dlLimit", strconv.FormatInt(opts.DownloadLimit, 10))
	}
	if opts.UploadLimit > 0 {
		_ = mw.WriteField("upLimit", strconv.FormatInt(opts.UploadLimit, 10))
	}
	if opts.RatioLimit > 0 {
		_ = mw.WriteField("ratioLimit", strconv.FormatFloat(opts.RatioLimit, 'f', 3, 64))
	}
	if opts.SeedingTimeLimit > 0 {
		_ = mw.WriteField("seedingTimeLimit", strconv.FormatInt(opts.SeedingTimeLimit, 10))
	}
	if opts.Rename != "" {
		_ = mw.WriteField("rename", opts.Rename)
	}
	if err := mw.Close(); err != nil {
		return nil, err
	}

	resp, err := c.doRequest(ctx, http.MethodPost, "/api/v2/torrents/add", &buf, mw.FormDataContentType())
	if err != nil {
		return nil, err
	}
	if strings.Contains(strings.ToLower(string(resp)), "fails") {
		return nil, &core.AppError{Code: core.ErrCodeBackendError, Message: "qBittorrent rejected torrent add"}
	}
	return &core.AddResult{
		Profile:     c.opts.Profile,
		BackendKind: core.BackendQBittorrent,
		Name:        opts.Rename,
	}, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	if err := c.ensureAuth(ctx); err != nil {
		return err
	}
	endpoint := "/api/v2/torrents/resume"
	if c.useV5StopAPI {
		endpoint = "/api/v2/torrents/start"
	}
	_, err := c.postForm(ctx, endpoint, url.Values{"hashes": {strings.Join(hashes, "|")}})
	return err
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	if err := c.ensureAuth(ctx); err != nil {
		return err
	}
	endpoint := "/api/v2/torrents/pause"
	if c.useV5StopAPI {
		endpoint = "/api/v2/torrents/stop"
	}
	_, err := c.postForm(ctx, endpoint, url.Values{"hashes": {strings.Join(hashes, "|")}})
	return err
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/delete", url.Values{
		"hashes":      {strings.Join(hashes, "|")},
		"deleteFiles": {strconv.FormatBool(deleteFiles)},
	})
	return err
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/recheck", url.Values{"hashes": {strings.Join(hashes, "|")}})
	return err
}

func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/reannounce", url.Values{"hashes": {strings.Join(hashes, "|")}})
	return err
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/torrents/files?hash="+url.QueryEscape(hash), nil, "")
	if err != nil {
		return nil, err
	}
	var items []struct {
		Index        int     `json:"index"`
		Name         string  `json:"name"`
		Size         int64   `json:"size"`
		Progress     float64 `json:"progress"`
		Priority     int     `json:"priority"`
		Availability float64 `json:"availability"`
		IsSeed       bool    `json:"is_seed"`
	}
	if err := json.Unmarshal(raw, &items); err != nil {
		return nil, err
	}
	out := make([]core.TorrentFile, 0, len(items))
	for i, it := range items {
		idx := it.Index
		if idx == 0 && i > 0 {
			idx = i
		}
		out = append(out, core.TorrentFile{
			Index:        idx,
			Path:         it.Name,
			Size:         it.Size,
			Progress:     it.Progress,
			Priority:     core.FilePriority(it.Priority),
			Availability: it.Availability,
			IsSeed:       it.IsSeed,
		})
	}
	return out, nil
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	ids := make([]string, len(fileIndices))
	for i, idx := range fileIndices {
		ids[i] = strconv.Itoa(idx)
	}
	_, err := c.postForm(ctx, "/api/v2/torrents/filePrio", url.Values{
		"hash":     {hash},
		"id":       {strings.Join(ids, "|")},
		"priority": {strconv.Itoa(int(priority))},
	})
	return err
}

func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/torrents/trackers?hash="+url.QueryEscape(hash), nil, "")
	if err != nil {
		return nil, err
	}
	var items []struct {
		URL           string `json:"url"`
		Status        int    `json:"status"`
		Tier          int    `json:"tier"`
		NumPeers      int    `json:"num_peers"`
		NumSeeds      int    `json:"num_seeds"`
		NumLeeches    int    `json:"num_leeches"`
		NumDownloaded int    `json:"num_downloaded"`
		Msg           string `json:"msg"`
	}
	if err := json.Unmarshal(raw, &items); err != nil {
		return nil, err
	}
	out := make([]core.Tracker, 0, len(items))
	for _, it := range items {
		out = append(out, core.Tracker{
			URL:           core.RedactURL(it.URL),
			Status:        mapQBTrackerStatus(it.Status),
			Tier:          it.Tier,
			NumPeers:      it.NumPeers,
			NumSeeds:      it.NumSeeds,
			NumLeeches:    it.NumLeeches,
			NumDownloaded: it.NumDownloaded,
			Message:       core.RedactString(it.Msg),
		})
	}
	return out, nil
}

func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/sync/torrentPeers?hash="+url.QueryEscape(hash), nil, "")
	if err != nil {
		return nil, err
	}
	var resp struct {
		Peers map[string]struct {
			IP         string  `json:"ip"`
			Port       int     `json:"port"`
			Client     string  `json:"client"`
			Country    string  `json:"country"`
			Progress   float64 `json:"progress"`
			DlSpeed    int64   `json:"dl_speed"`
			UpSpeed    int64   `json:"up_speed"`
			Downloaded int64   `json:"downloaded"`
			Uploaded   int64   `json:"uploaded"`
			Flags      string  `json:"flags"`
			Connection string  `json:"connection"`
		} `json:"peers"`
	}
	if err := json.Unmarshal(raw, &resp); err != nil {
		return nil, err
	}
	out := make([]core.Peer, 0, len(resp.Peers))
	for addr, p := range resp.Peers {
		ip := p.IP
		if ip == "" {
			ip = addr
		}
		out = append(out, core.Peer{
			Address:       ip,
			Port:          p.Port,
			Client:        p.Client,
			Country:       p.Country,
			Progress:      p.Progress,
			DownloadSpeed: p.DlSpeed,
			UploadSpeed:   p.UpSpeed,
			Downloaded:    p.Downloaded,
			Uploaded:      p.Uploaded,
			Flags:         p.Flags,
			Connection:    p.Connection,
		})
	}
	return out, nil
}

func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/torrents/pieceStates?hash="+url.QueryEscape(hash), nil, "")
	if err != nil {
		return nil, err
	}
	var states []int
	err = json.Unmarshal(raw, &states)
	return states, err
}

func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/addTrackers", url.Values{
		"hash": {hash},
		"urls": {strings.Join(urls, "\n")},
	})
	return err
}

func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/editTracker", url.Values{
		"hash":    {hash},
		"origUrl": {origURL},
		"newUrl":  {newURL},
	})
	return err
}

func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/removeTrackers", url.Values{
		"hash": {hash},
		"urls": {strings.Join(urls, "|")},
	})
	return err
}

func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/setLocation", url.Values{
		"hashes":   {strings.Join(hashes, "|")},
		"location": {location},
	})
	return err
}

func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/rename", url.Values{
		"hash": {hash},
		"name": {name},
	})
	return err
}

func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/renameFile", url.Values{
		"hash":    {hash},
		"oldPath": {oldPath},
		"newPath": {newPath},
	})
	return err
}

func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	var ep string
	switch action {
	case core.QueueTop:
		ep = "/api/v2/torrents/topPrio"
	case core.QueueBottom:
		ep = "/api/v2/torrents/bottomPrio"
	case core.QueueUp:
		ep = "/api/v2/torrents/increasePrio"
	case core.QueueDown:
		ep = "/api/v2/torrents/decreasePrio"
	default:
		return &core.AppError{Code: core.ErrCodeInvalidInput, Message: "invalid queue action: " + string(action)}
	}
	_, err := c.postForm(ctx, ep, url.Values{"hashes": {strings.Join(hashes, "|")}})
	return err
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	h := strings.Join(hashes, "|")
	if limits.DownloadLimit != nil {
		if _, err := c.postForm(ctx, "/api/v2/torrents/setDownloadLimit", url.Values{
			"hashes": {h},
			"limit":  {strconv.FormatInt(*limits.DownloadLimit, 10)},
		}); err != nil {
			return err
		}
	}
	if limits.UploadLimit != nil {
		if _, err := c.postForm(ctx, "/api/v2/torrents/setUploadLimit", url.Values{
			"hashes": {h},
			"limit":  {strconv.FormatInt(*limits.UploadLimit, 10)},
		}); err != nil {
			return err
		}
	}
	if limits.RatioLimit != nil || limits.SeedingTimeLimit != nil {
		ratio := "-2"
		if limits.RatioLimit != nil {
			ratio = strconv.FormatFloat(*limits.RatioLimit, 'f', 3, 64)
		}
		seedTime := "-2"
		if limits.SeedingTimeLimit != nil {
			seedTime = strconv.FormatInt(*limits.SeedingTimeLimit, 10)
		}
		if _, err := c.postForm(ctx, "/api/v2/torrents/setShareLimits", url.Values{
			"hashes":                   {h},
			"ratioLimit":               {ratio},
			"seedingTimeLimit":         {seedTime},
			"inactiveSeedingTimeLimit": {"-2"},
		}); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	h := strings.Join(hashes, "|")
	// qBittorrent sequential/first-last endpoints are toggles, so inspect current values for idempotency.
	if flags.Sequential != nil || flags.FirstLastPrio != nil {
		items, err := c.ListTorrents(ctx, core.ListFilter{Hashes: hashes})
		if err != nil {
			return err
		}
		var toggleSeq, toggleFL []string
		for _, it := range items {
			if flags.Sequential != nil && it.Sequential != *flags.Sequential {
				toggleSeq = append(toggleSeq, it.Hash)
			}
			if flags.FirstLastPrio != nil && it.FirstLastPrio != *flags.FirstLastPrio {
				toggleFL = append(toggleFL, it.Hash)
			}
		}
		if len(toggleSeq) > 0 {
			if _, err := c.postForm(ctx, "/api/v2/torrents/toggleSequentialDownload", url.Values{"hashes": {strings.Join(toggleSeq, "|")}}); err != nil {
				return err
			}
		}
		if len(toggleFL) > 0 {
			if _, err := c.postForm(ctx, "/api/v2/torrents/toggleFirstLastPiecePrio", url.Values{"hashes": {strings.Join(toggleFL, "|")}}); err != nil {
				return err
			}
		}
	}
	if flags.ForceStart != nil {
		if _, err := c.postForm(ctx, "/api/v2/torrents/setForceStart", url.Values{
			"hashes": {h},
			"value":  {strconv.FormatBool(*flags.ForceStart)},
		}); err != nil {
			return err
		}
	}
	if flags.SuperSeeding != nil {
		if _, err := c.postForm(ctx, "/api/v2/torrents/setSuperSeeding", url.Values{
			"hashes": {h},
			"value":  {strconv.FormatBool(*flags.SuperSeeding)},
		}); err != nil {
			return err
		}
	}
	if flags.AutoTMM != nil {
		if _, err := c.postForm(ctx, "/api/v2/torrents/setAutoManagement", url.Values{
			"hashes": {h},
			"enable": {strconv.FormatBool(*flags.AutoTMM)},
		}); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/torrents/categories", nil, "")
	if err != nil {
		return nil, err
	}
	var m map[string]struct {
		Name     string `json:"name"`
		SavePath string `json:"savePath"`
	}
	if err := json.Unmarshal(raw, &m); err != nil {
		return nil, err
	}
	out := make([]core.Category, 0, len(m))
	for k, v := range m {
		name := v.Name
		if name == "" {
			name = k
		}
		out = append(out, core.Category{Name: name, SavePath: v.SavePath})
	}
	return out, nil
}

func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/createCategory", url.Values{
		"category": {name},
		"savePath": {savePath},
	})
	return err
}

func (c *Client) EditCategory(ctx context.Context, name, savePath string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/editCategory", url.Values{
		"category": {name},
		"savePath": {savePath},
	})
	return err
}

func (c *Client) RemoveCategories(ctx context.Context, names []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/removeCategories", url.Values{
		"categories": {strings.Join(names, "\n")},
	})
	return err
}

func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/setCategory", url.Values{
		"hashes":   {strings.Join(hashes, "|")},
		"category": {category},
	})
	return err
}

func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/torrents/tags", nil, "")
	if err != nil {
		return nil, err
	}
	var tags []string
	err = json.Unmarshal(raw, &tags)
	return tags, err
}

func (c *Client) CreateTags(ctx context.Context, tags []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/createTags", url.Values{"tags": {strings.Join(tags, ",")}})
	return err
}

func (c *Client) DeleteTags(ctx context.Context, tags []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/deleteTags", url.Values{"tags": {strings.Join(tags, ",")}})
	return err
}

func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/addTags", url.Values{
		"hashes": {strings.Join(hashes, "|")},
		"tags":   {strings.Join(tags, ",")},
	})
	return err
}

func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	_, err := c.postForm(ctx, "/api/v2/torrents/removeTags", url.Values{
		"hashes": {strings.Join(hashes, "|")},
		"tags":   {strings.Join(tags, ",")},
	})
	return err
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/transfer/info", nil, "")
	if err != nil {
		return nil, err
	}
	var info struct {
		DlInfoSpeed      int64  `json:"dl_info_speed"`
		UpInfoSpeed      int64  `json:"up_info_speed"`
		DlInfoData       int64  `json:"dl_info_data"`
		UpInfoData       int64  `json:"up_info_data"`
		DlRateLimit      int64  `json:"dl_rate_limit"`
		UpRateLimit      int64  `json:"up_rate_limit"`
		DHTNodes         int    `json:"dht_nodes"`
		ConnectionStatus string `json:"connection_status"`
	}
	if err := json.Unmarshal(raw, &info); err != nil {
		return nil, err
	}
	altEnabled := false
	if modeRaw, mErr := c.doRequest(ctx, http.MethodGet, "/api/v2/transfer/speedLimitsMode", nil, ""); mErr == nil {
		altEnabled = strings.TrimSpace(string(modeRaw)) == "1"
	}
	c.mu.Lock()
	ver := c.appVersion
	if c.webAPIVersion != "" {
		ver = strings.TrimSpace(ver + " (WebAPI " + c.webAPIVersion + ")")
	}
	c.mu.Unlock()
	return &core.TransferStats{
		Profile:          c.opts.Profile,
		BackendKind:      core.BackendQBittorrent,
		BackendVersion:   ver,
		DownloadSpeed:    info.DlInfoSpeed,
		UploadSpeed:      info.UpInfoSpeed,
		DownloadedTotal:  info.DlInfoData,
		UploadedTotal:    info.UpInfoData,
		DownloadLimit:    info.DlRateLimit,
		UploadLimit:      info.UpRateLimit,
		AltSpeedEnabled:  altEnabled,
		DHTNodes:         info.DHTNodes,
		ConnectionStatus: info.ConnectionStatus,
	}, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	if limits.DownloadLimit != nil {
		if _, err := c.postForm(ctx, "/api/v2/transfer/setDownloadLimit", url.Values{
			"limit": {strconv.FormatInt(*limits.DownloadLimit, 10)},
		}); err != nil {
			return err
		}
	}
	if limits.UploadLimit != nil {
		if _, err := c.postForm(ctx, "/api/v2/transfer/setUploadLimit", url.Values{
			"limit": {strconv.FormatInt(*limits.UploadLimit, 10)},
		}); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	if _, err := c.postForm(ctx, "/api/v2/transfer/toggleSpeedLimitsMode", url.Values{}); err != nil {
		return false, err
	}
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/transfer/speedLimitsMode", nil, "")
	if err != nil {
		return false, err
	}
	return strings.TrimSpace(string(raw)) == "1", nil
}

func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	_, err := c.postForm(ctx, "/api/v2/transfer/banPeers", url.Values{"peers": {strings.Join(peers, "|")}})
	return err
}

func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/app/preferences", nil, "")
	if err != nil {
		return nil, err
	}
	var out map[string]any
	err = json.Unmarshal(raw, &out)
	return out, err
}

func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	payload, err := json.Marshal(prefs)
	if err != nil {
		return err
	}
	_, err = c.postForm(ctx, "/api/v2/app/setPreferences", url.Values{"json": {string(payload)}})
	return err
}

func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/log/main?normal=true&info=true&warning=true&critical=true", nil, "")
	if err != nil {
		return nil, err
	}
	var items []struct {
		ID        int64  `json:"id"`
		Message   string `json:"message"`
		Timestamp int64  `json:"timestamp"`
		Type      int    `json:"type"`
	}
	if err := json.Unmarshal(raw, &items); err != nil {
		return nil, err
	}
	out := make([]core.LogEntry, 0, len(items))
	for _, it := range items {
		lvl := "info"
		switch it.Type {
		case 4:
			lvl = "warning"
		case 8:
			lvl = "critical"
		}
		out = append(out, core.LogEntry{
			ID:        it.ID,
			Timestamp: it.Timestamp,
			Level:     lvl,
			Message:   core.RedactString(it.Message),
		})
	}
	if limit > 0 && len(out) > limit {
		out = out[len(out)-limit:]
	}
	return out, nil
}

// SearchRemote queries qBittorrent's built-in Python search plugins and cleans up the job.
func (c *Client) SearchRemote(ctx context.Context, query, category string, limit int) ([]core.SearchResult, error) {
	if category == "" {
		category = "all"
	}
	raw, err := c.postForm(ctx, "/api/v2/search/start", url.Values{
		"pattern":  {query},
		"plugins":  {"enabled"},
		"category": {category},
	})
	if err != nil {
		return nil, err
	}
	var started struct {
		ID int `json:"id"`
	}
	if err := json.Unmarshal(raw, &started); err != nil {
		return nil, err
	}
	defer func() {
		_, _ = c.postForm(context.Background(), "/api/v2/search/delete", url.Values{"id": {strconv.Itoa(started.ID)}})
	}()

	// Poll briefly for plugin job completion.
	deadline := time.Now().Add(8 * time.Second)
	for time.Now().Before(deadline) {
		stRaw, sErr := c.doRequest(ctx, http.MethodGet, "/api/v2/search/status?id="+strconv.Itoa(started.ID), nil, "")
		if sErr == nil {
			var statuses []struct {
				Status string `json:"status"`
			}
			if json.Unmarshal(stRaw, &statuses) == nil && len(statuses) > 0 && statuses[0].Status == "Stopped" {
				break
			}
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(250 * time.Millisecond):
		}
	}

	resURL := "/api/v2/search/results?id=" + strconv.Itoa(started.ID)
	if limit > 0 {
		resURL += "&limit=" + strconv.Itoa(limit)
	}
	resRaw, err := c.doRequest(ctx, http.MethodGet, resURL, nil, "")
	if err != nil {
		return nil, err
	}
	var resp struct {
		Results []struct {
			FileName   string `json:"fileName"`
			FileURL    string `json:"fileUrl"`
			FileSize   int64  `json:"fileSize"`
			NbSeeders  int    `json:"nbSeeders"`
			NbLeechers int    `json:"nbLeechers"`
			SiteURL    string `json:"siteUrl"`
			DescrLink  string `json:"descrLink"`
		} `json:"results"`
	}
	if err := json.Unmarshal(resRaw, &resp); err != nil {
		return nil, err
	}
	out := make([]core.SearchResult, 0, len(resp.Results))
	for _, r := range resp.Results {
		sr := core.SearchResult{
			Title:      r.FileName,
			Indexer:    r.SiteURL,
			SourceType: "qbittorrent-plugin",
			Size:       r.FileSize,
			Seeders:    r.NbSeeders,
			Leechers:   r.NbLeechers,
			DetailsURL: r.DescrLink,
		}
		if strings.HasPrefix(strings.ToLower(r.FileURL), "magnet:?") {
			sr.MagnetURI = r.FileURL
		} else {
			sr.DownloadURL = r.FileURL
		}
		out = append(out, sr)
	}
	return out, nil
}

// Remote RSS support aligned with qBittorrent /api/v2/rss/* endpoints.
func (c *Client) ListRemoteRSSFeeds(ctx context.Context) ([]core.RSSFeed, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/rss/items?withData=false", nil, "")
	if err != nil {
		return nil, err
	}
	var tree map[string]any
	if err := json.Unmarshal(raw, &tree); err != nil {
		return nil, err
	}
	feeds := make([]core.RSSFeed, 0)
	walkQBRSSFeeds("", tree, &feeds)
	return feeds, nil
}

func walkQBRSSFeeds(prefix string, node map[string]any, out *[]core.RSSFeed) {
	for k, v := range node {
		sub, ok := v.(map[string]any)
		if !ok {
			continue
		}
		name := k
		if prefix != "" {
			name = prefix + "/" + k
		}
		if rawURL, ok := sub["url"].(string); ok {
			*out = append(*out, core.RSSFeed{
				Name:    name,
				URL:     core.RedactURL(rawURL),
				Enabled: true,
			})
		} else {
			walkQBRSSFeeds(name, sub, out)
		}
	}
}

func (c *Client) AddRemoteRSSFeed(ctx context.Context, feedURL, path string) error {
	form := url.Values{"url": {feedURL}}
	if path != "" {
		form.Set("path", path)
	}
	_, err := c.postForm(ctx, "/api/v2/rss/addFeed", form)
	return err
}

func (c *Client) RemoveRemoteRSSFeed(ctx context.Context, path string) error {
	_, err := c.postForm(ctx, "/api/v2/rss/removeItem", url.Values{"path": {path}})
	return err
}

func (c *Client) ListRemoteRSSRules(ctx context.Context) ([]core.RSSRule, error) {
	raw, err := c.doRequest(ctx, http.MethodGet, "/api/v2/rss/rules", nil, "")
	if err != nil {
		return nil, err
	}
	var m map[string]struct {
		Enabled          bool     `json:"enabled"`
		MustContain      string   `json:"mustContain"`
		MustNotContain   string   `json:"mustNotContain"`
		UseRegex         bool     `json:"useRegex"`
		EpisodeFilter    string   `json:"episodeFilter"`
		SmartFilter      bool     `json:"smartFilter"`
		AffectedFeeds    []string `json:"affectedFeeds"`
		SavePath         string   `json:"savePath"`
		AssignedCategory string   `json:"assignedCategory"`
		AddPaused        bool     `json:"addPaused"`
	}
	if err := json.Unmarshal(raw, &m); err != nil {
		return nil, err
	}
	out := make([]core.RSSRule, 0, len(m))
	for name, r := range m {
		feeds := make([]string, len(r.AffectedFeeds))
		for i, u := range r.AffectedFeeds {
			feeds[i] = core.RedactURL(u)
		}
		out = append(out, core.RSSRule{
			Name:             name,
			Enabled:          r.Enabled,
			Feeds:            feeds,
			MustContain:      r.MustContain,
			MustNotContain:   r.MustNotContain,
			UseRegex:         r.UseRegex,
			EpisodeFilter:    r.EpisodeFilter,
			SmartFilter:      r.SmartFilter,
			SavePath:         r.SavePath,
			AssignedCategory: r.AssignedCategory,
			AddPaused:        r.AddPaused,
		})
	}
	return out, nil
}

func (c *Client) SetRemoteRSSRule(ctx context.Context, rule core.RSSRule) error {
	def := map[string]any{
		"enabled":          rule.Enabled,
		"mustContain":      rule.MustContain,
		"mustNotContain":   rule.MustNotContain,
		"useRegex":         rule.UseRegex,
		"episodeFilter":    rule.EpisodeFilter,
		"smartFilter":      rule.SmartFilter,
		"affectedFeeds":    rule.Feeds,
		"savePath":         rule.SavePath,
		"assignedCategory": rule.AssignedCategory,
		"addPaused":        rule.AddPaused,
	}
	payload, err := json.Marshal(def)
	if err != nil {
		return err
	}
	_, err = c.postForm(ctx, "/api/v2/rss/setRule", url.Values{
		"ruleName": {rule.Name},
		"ruleDef":  {string(payload)},
	})
	return err
}

func (c *Client) RemoveRemoteRSSRule(ctx context.Context, name string) error {
	_, err := c.postForm(ctx, "/api/v2/rss/removeRule", url.Values{"ruleName": {name}})
	return err
}

func convertQBTorrent(profile string, it qbTorrent) core.Torrent {
	tags := make([]string, 0)
	if strings.TrimSpace(it.Tags) != "" {
		for _, tag := range strings.Split(it.Tags, ",") {
			if s := strings.TrimSpace(tag); s != "" {
				tags = append(tags, s)
			}
		}
	}
	return core.RedactTorrent(core.Torrent{
		Profile:          profile,
		BackendKind:      core.BackendQBittorrent,
		Hash:             strings.ToLower(it.Hash),
		HashV2:           strings.ToLower(it.InfohashV2),
		Name:             it.Name,
		State:            normalizeQBState(it.State),
		RawState:         it.State,
		Progress:         it.Progress,
		Size:             it.Size,
		TotalSize:        it.TotalSize,
		Downloaded:       it.Downloaded,
		Uploaded:         it.Uploaded,
		DownloadSpeed:    it.Dlspeed,
		UploadSpeed:      it.Upspeed,
		Ratio:            it.Ratio,
		ETA:              it.ETA,
		NumSeeds:         it.NumSeeds,
		NumLeeches:       it.NumLeechs,
		TotalSeeds:       it.NumComplete,
		TotalLeeches:     it.NumIncomplete,
		Availability:     it.Availability,
		Priority:         it.Priority,
		Category:         it.Category,
		Tags:             tags,
		SavePath:         it.SavePath,
		ContentPath:      it.ContentPath,
		Tracker:          it.Tracker,
		Private:          it.Private,
		Sequential:       it.SeqDL,
		FirstLastPrio:    it.FLPiecePrio,
		ForceStart:       it.ForceStart,
		SuperSeeding:     it.SuperSeeding,
		AutoTMM:          it.AutoTMM,
		DownloadLimit:    it.DlLimit,
		UploadLimit:      it.UpLimit,
		RatioLimit:       it.RatioLimit,
		SeedingTimeLimit: it.SeedingTimeLimit,
		SeedingTime:      it.SeedingTime,
		AddedAt:          it.AddedOn,
		CompletedAt:      it.CompletionOn,
		MagnetURI:        it.MagnetURI,
		Comment:          it.Comment,
	})
}

func normalizeQBState(raw string) core.TorrentState {
	switch raw {
	case "downloading", "forcedDL":
		return core.StateDownloading
	case "uploading", "forcedUP":
		return core.StateSeeding
	case "stoppedDL", "stoppedUP":
		return core.StateStopped
	case "pausedDL", "pausedUP":
		return core.StatePaused
	case "checkingDL", "checkingUP", "checkingResumeData":
		return core.StateChecking
	case "queuedDL":
		return core.StateQueuedDL
	case "queuedUP":
		return core.StateQueuedUP
	case "stalledDL":
		return core.StateStalledDL
	case "stalledUP":
		return core.StateStalledUP
	case "metaDL", "forcedMetaDL":
		return core.StateMetadata
	case "moving":
		return core.StateMoving
	case "error", "missingFiles":
		return core.StateError
	default:
		return core.StateUnknown
	}
}

func mapQBFilterState(st string) string {
	switch strings.ToLower(st) {
	case "stopped", "paused":
		return "stopped"
	case "seeding":
		return "seeding"
	case "downloading":
		return "downloading"
	case "completed":
		return "completed"
	case "active":
		return "active"
	case "stalled":
		return "stalled"
	case "errored", "error":
		return "errored"
	default:
		return st
	}
}

func mapQBSort(s string) string {
	switch strings.ToLower(s) {
	case "dl_speed", "download_speed":
		return "dlspeed"
	case "up_speed", "upload_speed":
		return "upspeed"
	case "added_at", "added_on":
		return "added_on"
	default:
		return s
	}
}

func mapQBTrackerStatus(code int) string {
	switch code {
	case 0:
		return "disabled"
	case 1:
		return "not_contacted"
	case 2:
		return "working"
	case 3:
		return "updating"
	case 4:
		return "error"
	default:
		return "unknown"
	}
}

func isAtLeastVersion(ver string, major, minor, patch int) bool {
	parts := strings.Split(strings.TrimPrefix(strings.TrimSpace(ver), "v"), ".")
	nums := make([]int, 3)
	for i := 0; i < 3 && i < len(parts); i++ {
		nums[i], _ = strconv.Atoi(parts[i])
	}
	if nums[0] != major {
		return nums[0] > major
	}
	if nums[1] != minor {
		return nums[1] > minor
	}
	return nums[2] >= patch
}
