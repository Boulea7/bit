package rtorrent

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/base64"
	"encoding/xml"
	"fmt"
	"io"
	"net/http"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/core"
)

// Options configures an rTorrent XML-RPC HTTP gateway adapter (such as nginx/ruTorrent /RPC2).
type Options struct {
	Profile     string
	BaseURL     string
	Username    string
	Password    string
	Timeout     time.Duration
	InsecureTLS bool
}

// Client implements core.Backend for rTorrent XML-RPC.
type Client struct {
	opts       Options
	httpClient *http.Client
}

// New constructs an rTorrent XML-RPC client.
func New(opts Options) (*Client, error) {
	if strings.TrimSpace(opts.BaseURL) == "" {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "rtorrent rpc url is required"}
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
		httpClient: &http.Client{Timeout: opts.Timeout, Transport: transport},
	}, nil
}

func (c *Client) Name() string           { return c.opts.Profile }
func (c *Client) Kind() core.BackendKind { return core.BackendRTorrent }

func (c *Client) Capabilities() core.Capabilities {
	return core.Capabilities{
		PTWhitelisted: true,
		FilePriority:  true,
		Categories:    true,
		GlobalLimits:  true,
		Recheck:       true,
		Reannounce:    true,
		PeersInspect:  false,
	}
}

func (c *Client) callXML(ctx context.Context, method string, params ...any) (any, error) {
	var buf bytes.Buffer
	buf.WriteString(`<?xml version="1.0"?><methodCall><methodName>`)
	_ = xml.EscapeText(&buf, []byte(method))
	buf.WriteString(`</methodName><params>`)
	for _, p := range params {
		buf.WriteString("<param>")
		encodeXMLValue(&buf, p)
		buf.WriteString("</param>")
	}
	buf.WriteString(`</params></methodCall>`)

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.opts.BaseURL, &buf)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "text/xml")
	if c.opts.Username != "" {
		req.SetBasicAuth(c.opts.Username, c.opts.Password)
	}
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return nil, err
	}
	raw, err := io.ReadAll(resp.Body)
	resp.Body.Close()
	if err != nil {
		return nil, err
	}
	if resp.StatusCode == http.StatusUnauthorized || resp.StatusCode == http.StatusForbidden {
		return nil, &core.AppError{Code: core.ErrCodeAuthFailed, Message: "rtorrent XML-RPC authentication failed"}
	}
	if resp.StatusCode >= 400 {
		return nil, &core.AppError{Code: core.ErrCodeBackendError, Message: fmt.Sprintf("rtorrent HTTP %d", resp.StatusCode)}
	}
	return decodeXMLResponse(raw)
}

func (c *Client) Ping(ctx context.Context) (*core.TransferStats, error) {
	return c.GetTransferStats(ctx)
}

func (c *Client) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	val, err := c.callXML(ctx, "d.multicall2", "", "main",
		"d.hash=",
		"d.name=",
		"d.size_bytes=",
		"d.completed_bytes=",
		"d.up.total=",
		"d.down.rate=",
		"d.up.rate=",
		"d.ratio=",
		"d.is_active=",
		"d.complete=",
		"d.is_private=",
		"d.directory=",
		"d.custom1=",
		"d.message=",
	)
	if err != nil {
		return nil, err
	}
	rows, _ := val.([]any)
	hashSet := make(map[string]bool, len(f.Hashes))
	for _, h := range f.Hashes {
		hashSet[strings.ToLower(h)] = true
	}
	out := make([]core.Torrent, 0, len(rows))
	for _, r := range rows {
		cols, ok := r.([]any)
		if !ok || len(cols) < 14 {
			continue
		}
		hash := strings.ToLower(asStr(cols[0]))
		if len(hashSet) > 0 && !hashSet[hash] {
			continue
		}
		size := asInt(cols[2])
		done := asInt(cols[3])
		prog := 0.0
		if size > 0 {
			prog = float64(done) / float64(size)
		}
		active := asInt(cols[8]) == 1
		complete := asInt(cols[9]) == 1
		state := core.StateStopped
		if active {
			if complete {
				state = core.StateSeeding
			} else {
				state = core.StateDownloading
			}
		}
		t := core.RedactTorrent(core.Torrent{
			Profile:       c.opts.Profile,
			BackendKind:   core.BackendRTorrent,
			Hash:          hash,
			Name:          asStr(cols[1]),
			State:         state,
			Progress:      prog,
			Size:          size,
			TotalSize:     size,
			Downloaded:    done,
			Uploaded:      asInt(cols[4]),
			DownloadSpeed: asInt(cols[5]),
			UploadSpeed:   asInt(cols[6]),
			Ratio:         float64(asInt(cols[7])) / 1000.0,
			Private:       asInt(cols[10]) == 1,
			SavePath:      asStr(cols[11]),
			Category:      asStr(cols[12]),
			Error:         asStr(cols[13]),
		})
		if f.Category != "" && !strings.EqualFold(t.Category, f.Category) {
			continue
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
	rawBytes := opts.TorrentBytes
	if len(rawBytes) == 0 && opts.Source != "" && !strings.HasPrefix(strings.ToLower(opts.Source), "magnet:?") &&
		!strings.HasPrefix(strings.ToLower(opts.Source), "http://") && !strings.HasPrefix(strings.ToLower(opts.Source), "https://") {
		if b, err := os.ReadFile(opts.Source); err == nil {
			rawBytes = b
		}
	}

	var cmds []any
	if opts.SavePath != "" {
		cmds = append(cmds, "d.directory.set="+opts.SavePath)
	}
	if opts.Category != "" {
		cmds = append(cmds, "d.custom1.set="+opts.Category)
	}

	if len(rawBytes) > 0 {
		method := "load.raw_start"
		if opts.Paused {
			method = "load.raw"
		}
		params := append([]any{"", xmlBase64(rawBytes)}, cmds...)
		if _, err := c.callXML(ctx, method, params...); err != nil {
			return nil, err
		}
	} else if opts.Source != "" {
		method := "load.start"
		if opts.Paused {
			method = "load.normal"
		}
		params := append([]any{"", opts.Source}, cmds...)
		if _, err := c.callXML(ctx, method, params...); err != nil {
			return nil, err
		}
	} else {
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "source or torrent bytes required"}
	}
	return &core.AddResult{Profile: c.opts.Profile, BackendKind: core.BackendRTorrent}, nil
}

func (c *Client) StartTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		if _, err := c.callXML(ctx, "d.start", strings.ToUpper(h)); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) StopTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		if _, err := c.callXML(ctx, "d.stop", strings.ToUpper(h)); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	for _, h := range hashes {
		up := strings.ToUpper(h)
		_, _ = c.callXML(ctx, "d.stop", up)
		_, _ = c.callXML(ctx, "d.close", up)
		if _, err := c.callXML(ctx, "d.erase", up); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RecheckTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		if _, err := c.callXML(ctx, "d.check_hash", strings.ToUpper(h)); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ReannounceTorrents(ctx context.Context, hashes []string) error {
	for _, h := range hashes {
		if _, err := c.callXML(ctx, "d.tracker_announce", strings.ToUpper(h)); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	val, err := c.callXML(ctx, "f.multicall", strings.ToUpper(hash), "", "f.path=", "f.size_bytes=", "f.completed_chunks=", "f.size_chunks=", "f.priority=")
	if err != nil {
		return nil, err
	}
	rows, _ := val.([]any)
	out := make([]core.TorrentFile, 0, len(rows))
	for i, r := range rows {
		cols, ok := r.([]any)
		if !ok || len(cols) < 5 {
			continue
		}
		chunks := asInt(cols[3])
		prog := 0.0
		if chunks > 0 {
			prog = float64(asInt(cols[2])) / float64(chunks)
		}
		prio := core.PriorityNormal
		switch asInt(cols[4]) {
		case 0:
			prio = core.PrioritySkip
		case 2:
			prio = core.PriorityHigh
		}
		out = append(out, core.TorrentFile{Index: i, Path: asStr(cols[0]), Size: asInt(cols[1]), Progress: prog, Priority: prio})
	}
	return out, nil
}

func (c *Client) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	val := int64(1)
	if priority == core.PrioritySkip {
		val = 0
	} else if priority >= core.PriorityHigh {
		val = 2
	}
	up := strings.ToUpper(hash)
	for _, idx := range fileIndices {
		target := fmt.Sprintf("%s:f%d", up, idx)
		if _, err := c.callXML(ctx, "f.priority.set", target, val); err != nil {
			return err
		}
	}
	_, err := c.callXML(ctx, "d.update_priorities", up)
	return err
}

func (c *Client) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	val, err := c.callXML(ctx, "t.multicall", strings.ToUpper(hash), "", "t.url=", "t.group=", "t.is_enabled=", "t.scrape_complete=", "t.scrape_incomplete=")
	if err != nil {
		return nil, err
	}
	rows, _ := val.([]any)
	out := make([]core.Tracker, 0, len(rows))
	for _, r := range rows {
		cols, ok := r.([]any)
		if !ok || len(cols) < 5 {
			continue
		}
		st := "working"
		if asInt(cols[2]) == 0 {
			st = "disabled"
		}
		out = append(out, core.Tracker{
			URL:        core.RedactURL(asStr(cols[0])),
			Tier:       int(asInt(cols[1])),
			Status:     st,
			NumSeeds:   int(asInt(cols[3])),
			NumLeeches: int(asInt(cols[4])),
		})
	}
	return out, nil
}

func (c *Client) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	return nil, core.NewUnsupportedError(core.BackendRTorrent, "GetPeers")
}

func (c *Client) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	return nil, core.NewUnsupportedError(core.BackendRTorrent, "GetPieceStates")
}

func (c *Client) AddTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "AddTrackers")
}

func (c *Client) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "EditTracker")
}

func (c *Client) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "RemoveTrackers")
}

func (c *Client) SetLocation(ctx context.Context, hashes []string, location string) error {
	for _, h := range hashes {
		if _, err := c.callXML(ctx, "d.directory.set", strings.ToUpper(h), location); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) RenameTorrent(ctx context.Context, hash, name string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "RenameTorrent")
}

func (c *Client) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "RenameFile")
}

func (c *Client) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "SetQueuePriority")
}

func (c *Client) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "SetTorrentLimits")
}

func (c *Client) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "SetTorrentFlags")
}

func (c *Client) ListCategories(ctx context.Context) ([]core.Category, error) {
	items, err := c.ListTorrents(ctx, core.ListFilter{})
	if err != nil {
		return nil, err
	}
	seen := make(map[string]bool)
	out := make([]core.Category, 0)
	for _, it := range items {
		if it.Category != "" && !seen[it.Category] {
			seen[it.Category] = true
			out = append(out, core.Category{Name: it.Category})
		}
	}
	return out, nil
}

func (c *Client) CreateCategory(ctx context.Context, name, savePath string) error { return nil }
func (c *Client) EditCategory(ctx context.Context, name, savePath string) error   { return nil }
func (c *Client) RemoveCategories(ctx context.Context, names []string) error      { return nil }

func (c *Client) SetCategory(ctx context.Context, hashes []string, category string) error {
	for _, h := range hashes {
		if _, err := c.callXML(ctx, "d.custom1.set", strings.ToUpper(h), category); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ListTags(ctx context.Context) ([]string, error) {
	return nil, core.NewUnsupportedError(core.BackendRTorrent, "ListTags")
}

func (c *Client) CreateTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "CreateTags")
}

func (c *Client) DeleteTags(ctx context.Context, tags []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "DeleteTags")
}

func (c *Client) AddTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "AddTags")
}

func (c *Client) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "RemoveTags")
}

func (c *Client) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	ver, err := c.callXML(ctx, "system.client_version")
	if err != nil {
		return nil, err
	}
	dlRate, _ := c.callXML(ctx, "throttle.global_down.rate")
	upRate, _ := c.callXML(ctx, "throttle.global_up.rate")
	dlMax, _ := c.callXML(ctx, "throttle.global_down.max_rate")
	upMax, _ := c.callXML(ctx, "throttle.global_up.max_rate")
	return &core.TransferStats{
		Profile:          c.opts.Profile,
		BackendKind:      core.BackendRTorrent,
		BackendVersion:   "rTorrent " + asStr(ver),
		DownloadSpeed:    asInt(dlRate),
		UploadSpeed:      asInt(upRate),
		DownloadLimit:    asInt(dlMax),
		UploadLimit:      asInt(upMax),
		ConnectionStatus: "connected",
	}, nil
}

func (c *Client) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	if limits.DownloadLimit != nil {
		if _, err := c.callXML(ctx, "throttle.global_down.max_rate.set", "", *limits.DownloadLimit); err != nil {
			return err
		}
	}
	if limits.UploadLimit != nil {
		if _, err := c.callXML(ctx, "throttle.global_up.max_rate.set", "", *limits.UploadLimit); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ToggleAltSpeed(ctx context.Context) (bool, error) {
	return false, core.NewUnsupportedError(core.BackendRTorrent, "ToggleAltSpeed")
}

func (c *Client) BanPeers(ctx context.Context, peers []string) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "BanPeers")
}

func (c *Client) GetPreferences(ctx context.Context) (map[string]any, error) {
	return nil, core.NewUnsupportedError(core.BackendRTorrent, "GetPreferences")
}

func (c *Client) SetPreferences(ctx context.Context, prefs map[string]any) error {
	return core.NewUnsupportedError(core.BackendRTorrent, "SetPreferences")
}

func (c *Client) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	return nil, core.NewUnsupportedError(core.BackendRTorrent, "GetLogs")
}

type xmlBase64 []byte

func encodeXMLValue(buf *bytes.Buffer, v any) {
	buf.WriteString("<value>")
	switch val := v.(type) {
	case string:
		buf.WriteString("<string>")
		_ = xml.EscapeText(buf, []byte(val))
		buf.WriteString("</string>")
	case int:
		buf.WriteString("<i8>" + strconv.Itoa(val) + "</i8>")
	case int64:
		buf.WriteString("<i8>" + strconv.FormatInt(val, 10) + "</i8>")
	case xmlBase64:
		buf.WriteString("<base64>" + base64.StdEncoding.EncodeToString(val) + "</base64>")
	default:
		buf.WriteString("<string>")
		_ = xml.EscapeText(buf, []byte(fmt.Sprint(val)))
		buf.WriteString("</string>")
	}
	buf.WriteString("</value>")
}

func decodeXMLResponse(raw []byte) (any, error) {
	dec := xml.NewDecoder(bytes.NewReader(raw))
	for {
		tok, err := dec.Token()
		if err != nil {
			return nil, err
		}
		if se, ok := tok.(xml.StartElement); ok {
			if se.Name.Local == "fault" {
				v, _ := readXMLValue(dec)
				return nil, &core.AppError{Code: core.ErrCodeBackendError, Message: fmt.Sprintf("rtorrent XML-RPC fault: %v", v)}
			}
			if se.Name.Local == "value" {
				return readXMLValueInner(dec)
			}
		}
	}
}

func readXMLValue(dec *xml.Decoder) (any, error) {
	for {
		tok, err := dec.Token()
		if err != nil {
			return nil, err
		}
		if se, ok := tok.(xml.StartElement); ok && se.Name.Local == "value" {
			return readXMLValueInner(dec)
		}
	}
}

func readXMLValueInner(dec *xml.Decoder) (any, error) {
	var text strings.Builder
	for {
		tok, err := dec.Token()
		if err != nil {
			return nil, err
		}
		switch t := tok.(type) {
		case xml.CharData:
			text.Write(t)
		case xml.StartElement:
			switch t.Name.Local {
			case "string":
				var s string
				if err := dec.DecodeElement(&s, &t); err != nil {
					return nil, err
				}
				consumeUntilEnd(dec, "value")
				return s, nil
			case "int", "i4", "i8":
				var s string
				if err := dec.DecodeElement(&s, &t); err != nil {
					return nil, err
				}
				n, _ := strconv.ParseInt(strings.TrimSpace(s), 10, 64)
				consumeUntilEnd(dec, "value")
				return n, nil
			case "array":
				arr, err := readXMLArray(dec)
				if err != nil {
					return nil, err
				}
				consumeUntilEnd(dec, "value")
				return arr, nil
			default:
				_ = dec.Skip()
			}
		case xml.EndElement:
			if t.Name.Local == "value" {
				return strings.TrimSpace(text.String()), nil
			}
		}
	}
}

func readXMLArray(dec *xml.Decoder) ([]any, error) {
	items := make([]any, 0)
	for {
		tok, err := dec.Token()
		if err != nil {
			return nil, err
		}
		switch t := tok.(type) {
		case xml.StartElement:
			if t.Name.Local == "value" {
				v, err := readXMLValueInner(dec)
				if err != nil {
					return nil, err
				}
				items = append(items, v)
			}
		case xml.EndElement:
			if t.Name.Local == "array" {
				return items, nil
			}
		}
	}
}

func consumeUntilEnd(dec *xml.Decoder, tag string) {
	for {
		tok, err := dec.Token()
		if err != nil {
			return
		}
		if ee, ok := tok.(xml.EndElement); ok && ee.Name.Local == tag {
			return
		}
	}
}

func asStr(v any) string {
	if s, ok := v.(string); ok {
		return s
	}
	return fmt.Sprint(v)
}

func asInt(v any) int64 {
	switch n := v.(type) {
	case int64:
		return n
	case int:
		return int64(n)
	case string:
		p, _ := strconv.ParseInt(n, 10, 64)
		return p
	default:
		return 0
	}
}
