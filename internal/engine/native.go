package engine

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/torrentmeta"
	"github.com/anacrolix/torrent"
	"github.com/anacrolix/torrent/metainfo"
	"github.com/anacrolix/torrent/storage"
	"github.com/anacrolix/torrent/types"
	"golang.org/x/time/rate"
)

// NativeConfig configures the built-in pure-Go BitTorrent engine.
type NativeConfig struct {
	ProfileName    string
	StateDir       string
	DownloadDir    string
	ListenPort     int
	DisableDHT     bool
	DisableUTP     bool
	NoDefaultPort  bool
	EnforcePTGuard bool
	StreamBaseURL  string
}

type speedSample struct {
	readBytes    int64
	writtenBytes int64
	dlSpeed      int64
	upSpeed      int64
	sampledAt    time.Time
}

// NativeEngine implements core.Backend and core.StreamBackend using anacrolix/torrent.
type NativeEngine struct {
	cfg         NativeConfig
	client      *torrent.Client
	downLimiter *rate.Limiter
	upLimiter   *rate.Limiter
	statePath   string
	torrentDir  string

	mu        sync.RWMutex
	state     *persistedState
	torrents  map[string]*torrent.Torrent
	samples   map[string]*speedSample
	logs      []core.LogEntry
	nextLogID int64
	stopCh    chan struct{}
	closeOnce sync.Once
}

// NewNativeEngine starts the built-in BitTorrent engine and restores persisted tasks.
func NewNativeEngine(cfg NativeConfig) (*NativeEngine, error) {
	if cfg.ProfileName == "" {
		cfg.ProfileName = "native"
	}
	if cfg.StateDir == "" {
		return nil, errors.New("state_dir is required for native engine")
	}
	if cfg.DownloadDir == "" {
		cfg.DownloadDir = filepath.Join(cfg.StateDir, "downloads")
	}
	if err := os.MkdirAll(cfg.StateDir, 0o755); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(cfg.DownloadDir, 0o755); err != nil {
		return nil, err
	}
	torrentDir := filepath.Join(cfg.StateDir, "torrents")
	if err := os.MkdirAll(torrentDir, 0o755); err != nil {
		return nil, err
	}

	statePath := filepath.Join(cfg.StateDir, "state.json")
	st, err := loadState(statePath)
	if err != nil {
		return nil, fmt.Errorf("load native engine state: %w", err)
	}

	downLim := rate.NewLimiter(rate.Inf, 1<<20)
	upLim := rate.NewLimiter(rate.Inf, 1<<20)

	tcfg := torrent.NewDefaultClientConfig()
	tcfg.DataDir = cfg.DownloadDir
	tcfg.Seed = true
	tcfg.NoDHT = cfg.DisableDHT
	tcfg.DisableUTP = cfg.DisableUTP
	if cfg.NoDefaultPort {
		tcfg.ListenPort = 0
	} else if cfg.ListenPort > 0 {
		tcfg.ListenPort = cfg.ListenPort
	}
	// Honest non-spoofed client identity.
	tcfg.PeerID = generatePeerID()
	tcfg.HTTPUserAgent = "bit/0.1"
	tcfg.DownloadRateLimiter = downLim
	tcfg.UploadRateLimiter = upLim

	cl, err := torrent.NewClient(tcfg)
	if err != nil {
		return nil, fmt.Errorf("start native torrent client: %w", err)
	}

	eng := &NativeEngine{
		cfg:         cfg,
		client:      cl,
		downLimiter: downLim,
		upLimiter:   upLim,
		statePath:   statePath,
		torrentDir:  torrentDir,
		state:       st,
		torrents:    make(map[string]*torrent.Torrent),
		samples:     make(map[string]*speedSample),
		logs:        make([]core.LogEntry, 0, 64),
		stopCh:      make(chan struct{}),
	}

	eng.applyGlobalLimitersLocked()
	eng.restorePersistedTorrents()
	eng.appendLog("info", "native BitTorrent engine started")

	go eng.maintenanceLoop()
	return eng, nil
}

// RawClient exposes the underlying anacrolix/torrent client for integration tests.
func (e *NativeEngine) RawClient() *torrent.Client {
	return e.client
}

// RawTorrent exposes an active torrent handle by hash.
func (e *NativeEngine) RawTorrent(hash string) (*torrent.Torrent, bool) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	t, ok := e.torrents[strings.ToLower(hash)]
	return t, ok
}

// Close stops background loops, persists state, and shuts down the BitTorrent client.
func (e *NativeEngine) Close() error {
	var retErr error
	e.closeOnce.Do(func() {
		close(e.stopCh)
		e.mu.Lock()
		_ = saveState(e.statePath, e.state)
		e.mu.Unlock()
		errs := e.client.Close()
		if len(errs) > 0 {
			retErr = errs[0]
		}
	})
	return retErr
}

func (e *NativeEngine) Name() string           { return e.cfg.ProfileName }
func (e *NativeEngine) Kind() core.BackendKind { return core.BackendNative }

func (e *NativeEngine) Capabilities() core.Capabilities {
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

func (e *NativeEngine) Ping(ctx context.Context) (*core.TransferStats, error) {
	return e.GetTransferStats(ctx)
}

func (e *NativeEngine) AddTorrent(ctx context.Context, opts core.AddOptions) (*core.AddResult, error) {
	var rawBytes []byte
	var spec *torrent.TorrentSpec
	var meta *core.TorrentMeta
	var err error

	switch {
	case len(opts.TorrentBytes) > 0:
		rawBytes = opts.TorrentBytes
	case strings.HasPrefix(strings.ToLower(strings.TrimSpace(opts.Source)), "magnet:?"):
		meta, err = torrentmeta.ParseMagnet(opts.Source)
		if err != nil {
			return nil, err
		}
		spec, err = torrent.TorrentSpecFromMagnetUri(opts.Source)
		if err != nil {
			return nil, err
		}
	case strings.HasPrefix(strings.ToLower(strings.TrimSpace(opts.Source)), "http://") ||
		strings.HasPrefix(strings.ToLower(strings.TrimSpace(opts.Source)), "https://"):
		rawBytes, err = fetchURLBytes(ctx, opts.Source)
		if err != nil {
			return nil, err
		}
	case strings.TrimSpace(opts.Source) != "":
		rawBytes, err = os.ReadFile(opts.Source)
		if err != nil {
			return nil, err
		}
	default:
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "torrent source or bytes required"}
	}

	if len(rawBytes) > 0 {
		meta, err = torrentmeta.InspectBytes(rawBytes)
		if err != nil {
			return nil, err
		}
		mi, miErr := metainfo.Load(bytes.NewReader(rawBytes))
		if miErr != nil {
			return nil, fmt.Errorf("load metainfo: %w", miErr)
		}
		spec, err = torrent.TorrentSpecFromMetaInfoErr(mi)
		if err != nil {
			return nil, fmt.Errorf("build torrent spec: %w", err)
		}
	}

	// Enforce BEP 27 private torrent guard even when called directly without the router.
	isPrivate := meta != nil && (meta.Private || meta.ContainsPasskey)
	if isPrivate && e.cfg.EnforcePTGuard && !opts.AllowPrivateNative {
		return nil, core.NewPTBlockedError(e.cfg.ProfileName, core.BackendNative, nil)
	}

	saveDir := opts.SavePath
	e.mu.RLock()
	if saveDir == "" && opts.Category != "" {
		if cat, ok := e.state.Categories[opts.Category]; ok && cat.SavePath != "" {
			saveDir = cat.SavePath
		}
	}
	e.mu.RUnlock()
	if saveDir == "" {
		saveDir = e.cfg.DownloadDir
	}
	if err := os.MkdirAll(saveDir, 0o755); err != nil {
		return nil, err
	}
	spec.Storage = storage.NewFile(saveDir)

	if opts.Rename != "" {
		spec.DisplayName = opts.Rename
	}

	t, _, err := e.client.AddTorrentSpec(spec)
	if err != nil {
		return nil, fmt.Errorf("add torrent to native engine: %w", err)
	}

	hash := strings.ToLower(t.InfoHash().HexString())
	torrentFilePath := ""
	if len(rawBytes) > 0 {
		torrentFilePath = filepath.Join(e.torrentDir, hash+".torrent")
		_ = os.WriteFile(torrentFilePath, rawBytes, 0o600)
	}

	now := time.Now().Unix()
	name := t.Name()
	if name == "" && meta != nil {
		name = meta.Name
	}
	if opts.Rename != "" {
		name = opts.Rename
		t.SetDisplayName(name)
	}

	rec := &persistedTorrent{
		Hash:             hash,
		Name:             name,
		Source:           opts.Source,
		TorrentFile:      torrentFilePath,
		SavePath:         saveDir,
		Category:         opts.Category,
		Tags:             dedupeStrings(opts.Tags),
		Stopped:          opts.Paused,
		Sequential:       opts.Sequential,
		FirstLastPrio:    opts.FirstLastPiecePrio,
		DownloadLimit:    opts.DownloadLimit,
		UploadLimit:      opts.UploadLimit,
		RatioLimit:       opts.RatioLimit,
		SeedingTimeLimit: opts.SeedingTimeLimit,
		AddedAt:          now,
		Private:          isPrivate,
	}
	if meta != nil {
		rec.Comment = meta.Comment
	}
	if opts.AutoTMM != nil {
		rec.AutoTMM = *opts.AutoTMM
	}

	e.mu.Lock()
	rec.Priority = len(e.state.Torrents) + 1
	e.state.Torrents[hash] = rec
	e.torrents[hash] = t
	for _, tag := range rec.Tags {
		e.addGlobalTagLocked(tag)
	}
	_ = saveState(e.statePath, e.state)
	e.mu.Unlock()

	e.applyTorrentControls(t, rec)
	e.appendLog("info", fmt.Sprintf("added torrent %s (%s)", hash[:minInt(8, len(hash))], name))

	var warnings []string
	if isPrivate {
		warnings = append(warnings, "private torrent added to native engine with explicit override")
	}
	return &core.AddResult{
		Profile:     e.cfg.ProfileName,
		BackendKind: core.BackendNative,
		Hash:        hash,
		Name:        name,
		Private:     isPrivate,
		Warnings:    warnings,
	}, nil
}

func (e *NativeEngine) ListTorrents(ctx context.Context, filter core.ListFilter) ([]core.Torrent, error) {
	e.mu.RLock()
	hashes := make([]string, 0, len(e.state.Torrents))
	for h := range e.state.Torrents {
		hashes = append(hashes, h)
	}
	e.mu.RUnlock()

	hashSet := make(map[string]bool, len(filter.Hashes))
	for _, h := range filter.Hashes {
		hashSet[strings.ToLower(h)] = true
	}

	out := make([]core.Torrent, 0, len(hashes))
	for _, h := range hashes {
		if len(hashSet) > 0 && !hashSet[h] {
			continue
		}
		item, err := e.GetTorrent(ctx, h)
		if err != nil {
			continue
		}
		if !matchesFilter(*item, filter) {
			continue
		}
		out = append(out, *item)
	}

	sortTorrents(out, filter.Sort, filter.Reverse)
	if filter.Offset > 0 {
		if filter.Offset >= len(out) {
			return []core.Torrent{}, nil
		}
		out = out[filter.Offset:]
	}
	if filter.Limit > 0 && filter.Limit < len(out) {
		out = out[:filter.Limit]
	}
	return out, nil
}

func (e *NativeEngine) GetTorrent(ctx context.Context, hash string) (*core.Torrent, error) {
	key := strings.ToLower(hash)
	e.mu.RLock()
	rec, ok := e.state.Torrents[key]
	t := e.torrents[key]
	sample := e.samples[key]
	e.mu.RUnlock()
	if !ok || t == nil {
		return nil, core.NewNotFoundError("torrent", hash)
	}

	item := e.snapshotTorrent(t, rec, sample)
	return &item, nil
}

func (e *NativeEngine) StartTorrents(ctx context.Context, hashes []string) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		rec.Stopped = false
		e.applyTorrentControls(t, rec)
		return nil
	})
}

func (e *NativeEngine) StopTorrents(ctx context.Context, hashes []string) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		rec.Stopped = true
		e.applyTorrentControls(t, rec)
		return nil
	})
}

func (e *NativeEngine) RemoveTorrents(ctx context.Context, hashes []string, deleteFiles bool) error {
	e.mu.Lock()
	targets := e.resolveHashesLocked(hashes)
	if len(targets) == 0 {
		e.mu.Unlock()
		return core.NewNotFoundError("torrent", strings.Join(hashes, ","))
	}
	type cleanup struct {
		hash        string
		t           *torrent.Torrent
		savePath    string
		name        string
		torrentFile string
		filePaths   []string
	}
	items := make([]cleanup, 0, len(targets))
	for _, h := range targets {
		rec := e.state.Torrents[h]
		t := e.torrents[h]
		c := cleanup{hash: h, t: t}
		if rec != nil {
			c.savePath = rec.SavePath
			c.name = rec.Name
			c.torrentFile = rec.TorrentFile
		}
		if t != nil && t.Info() != nil {
			for _, f := range t.Files() {
				c.filePaths = append(c.filePaths, filepath.Join(c.savePath, f.Path()))
			}
		}
		delete(e.state.Torrents, h)
		delete(e.torrents, h)
		delete(e.samples, h)
		items = append(items, c)
	}
	_ = saveState(e.statePath, e.state)
	e.mu.Unlock()

	for _, item := range items {
		if item.t != nil {
			item.t.Drop()
		}
		if item.torrentFile != "" {
			_ = os.Remove(item.torrentFile)
		}
		if deleteFiles && item.savePath != "" {
			for _, fp := range item.filePaths {
				_ = os.Remove(fp)
			}
			if item.name != "" {
				candidate := filepath.Join(item.savePath, item.name)
				if candidate != item.savePath {
					_ = os.RemoveAll(candidate)
				}
			}
		}
	}
	return nil
}

func (e *NativeEngine) RecheckTorrents(ctx context.Context, hashes []string) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		if t.Info() == nil {
			return nil
		}
		return t.VerifyDataContext(ctx)
	})
}

func (e *NativeEngine) ReannounceTorrents(ctx context.Context, hashes []string) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		t.Reannounce()
		return nil
	})
}

func (e *NativeEngine) GetFiles(ctx context.Context, hash string) ([]core.TorrentFile, error) {
	t, rec, err := e.getHandle(hash)
	if err != nil {
		return nil, err
	}
	if t.Info() == nil {
		return []core.TorrentFile{}, nil
	}
	files := t.Files()
	out := make([]core.TorrentFile, 0, len(files))
	for i, f := range files {
		prog := 0.0
		if f.Length() > 0 {
			prog = float64(f.BytesCompleted()) / float64(f.Length())
		}
		prio := mapFromAnacrolixPrio(f.Priority())
		if rec != nil && rec.FilePriorities != nil {
			if saved, ok := rec.FilePriorities[i]; ok {
				prio = core.FilePriority(saved)
			}
		}
		out = append(out, core.TorrentFile{
			Index:    i,
			Path:     f.Path(),
			Size:     f.Length(),
			Progress: prog,
			Priority: prio,
		})
	}
	return out, nil
}

func (e *NativeEngine) SetFilePriority(ctx context.Context, hash string, fileIndices []int, priority core.FilePriority) error {
	t, rec, err := e.getHandle(hash)
	if err != nil {
		return err
	}
	if t.Info() == nil {
		return &core.AppError{Code: core.ErrCodeInvalidInput, Message: "torrent metadata not yet available"}
	}
	files := t.Files()
	aprio := mapToAnacrolixPrio(priority)

	e.mu.Lock()
	if rec.FilePriorities == nil {
		rec.FilePriorities = make(map[int]int)
	}
	for _, idx := range fileIndices {
		if idx < 0 || idx >= len(files) {
			e.mu.Unlock()
			return &core.AppError{Code: core.ErrCodeInvalidInput, Message: fmt.Sprintf("file index %d out of range", idx)}
		}
		files[idx].SetPriority(aprio)
		rec.FilePriorities[idx] = int(priority)
	}
	_ = saveState(e.statePath, e.state)
	e.mu.Unlock()
	return nil
}

func (e *NativeEngine) GetTrackers(ctx context.Context, hash string) ([]core.Tracker, error) {
	t, _, err := e.getHandle(hash)
	if err != nil {
		return nil, err
	}
	mi := t.Metainfo()
	tiers := mi.UpvertedAnnounceList()
	out := make([]core.Tracker, 0)
	for tierIdx, tier := range tiers {
		for _, tr := range tier {
			out = append(out, core.Tracker{
				URL:    core.RedactURL(tr),
				Status: "working",
				Tier:   tierIdx,
			})
		}
	}
	return out, nil
}

func (e *NativeEngine) GetPeers(ctx context.Context, hash string) ([]core.Peer, error) {
	t, _, err := e.getHandle(hash)
	if err != nil {
		return nil, err
	}
	conns := t.PeerConns()
	out := make([]core.Peer, 0, len(conns))
	numPieces := 0
	if t.Info() != nil {
		numPieces = t.NumPieces()
	}
	for _, pc := range conns {
		st := pc.Stats()
		prog := 0.0
		if numPieces > 0 && pc.PeerPieces() != nil {
			prog = float64(pc.PeerPieces().GetCardinality()) / float64(numPieces)
		}
		out = append(out, core.Peer{
			Address:       pc.RemoteAddr.String(),
			Connection:    pc.Network,
			Progress:      prog,
			DownloadSpeed: int64(pc.DownloadRate()),
			Downloaded:    st.BytesReadUsefulData.Int64(),
			Uploaded:      st.BytesWrittenData.Int64(),
		})
	}
	return out, nil
}

func (e *NativeEngine) GetPieceStates(ctx context.Context, hash string) ([]int, error) {
	t, _, err := e.getHandle(hash)
	if err != nil {
		return nil, err
	}
	if t.Info() == nil {
		return []int{}, nil
	}
	n := t.NumPieces()
	states := make([]int, n)
	for i := 0; i < n; i++ {
		ps := t.PieceState(i)
		switch {
		case ps.Complete:
			states[i] = 2
		case ps.Partial || ps.Checking:
			states[i] = 1
		default:
			states[i] = 0
		}
	}
	return states, nil
}

func (e *NativeEngine) AddTrackers(ctx context.Context, hash string, urls []string) error {
	t, rec, err := e.getHandle(hash)
	if err != nil {
		return err
	}
	tiers := make([][]string, 0, len(urls))
	for _, u := range urls {
		if strings.TrimSpace(u) != "" {
			tiers = append(tiers, []string{strings.TrimSpace(u)})
		}
	}
	t.AddTrackers(tiers)
	e.mu.Lock()
	rec.ExtraTrackers = append(rec.ExtraTrackers, tiers...)
	_ = saveState(e.statePath, e.state)
	e.mu.Unlock()
	return nil
}

func (e *NativeEngine) EditTracker(ctx context.Context, hash, origURL, newURL string) error {
	t, _, err := e.getHandle(hash)
	if err != nil {
		return err
	}
	mi := t.Metainfo()
	tiers := mi.UpvertedAnnounceList()
	changed := false
	for i := range tiers {
		for j := range tiers[i] {
			if tiers[i][j] == origURL {
				tiers[i][j] = newURL
				changed = true
			}
		}
	}
	if !changed {
		return core.NewNotFoundError("tracker", core.RedactURL(origURL))
	}
	t.ModifyTrackers(tiers)
	return nil
}

func (e *NativeEngine) RemoveTrackers(ctx context.Context, hash string, urls []string) error {
	t, _, err := e.getHandle(hash)
	if err != nil {
		return err
	}
	drop := make(map[string]bool, len(urls))
	for _, u := range urls {
		drop[u] = true
	}
	mi := t.Metainfo()
	tiers := mi.UpvertedAnnounceList()
	kept := make([][]string, 0, len(tiers))
	for _, tier := range tiers {
		row := make([]string, 0, len(tier))
		for _, u := range tier {
			if !drop[u] {
				row = append(row, u)
			}
		}
		if len(row) > 0 {
			kept = append(kept, row)
		}
	}
	t.ModifyTrackers(kept)
	return nil
}

func (e *NativeEngine) SetLocation(ctx context.Context, hashes []string, location string) error {
	if err := os.MkdirAll(location, 0o755); err != nil {
		return err
	}
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		oldDir := rec.SavePath
		if oldDir == location {
			return nil
		}
		if t.Info() != nil {
			for _, f := range t.Files() {
				src := filepath.Join(oldDir, f.Path())
				dst := filepath.Join(location, f.Path())
				if _, err := os.Stat(src); err == nil {
					_ = os.MkdirAll(filepath.Dir(dst), 0o755)
					_ = os.Rename(src, dst)
				}
			}
		}
		rec.SavePath = location
		return nil
	})
}

func (e *NativeEngine) RenameTorrent(ctx context.Context, hash, name string) error {
	t, rec, err := e.getHandle(hash)
	if err != nil {
		return err
	}
	t.SetDisplayName(name)
	e.mu.Lock()
	rec.Name = name
	_ = saveState(e.statePath, e.state)
	e.mu.Unlock()
	return nil
}

func (e *NativeEngine) RenameFile(ctx context.Context, hash, oldPath, newPath string) error {
	return core.NewUnsupportedError(core.BackendNative, "RenameFile")
}

func (e *NativeEngine) SetQueuePriority(ctx context.Context, hashes []string, action core.QueueAction) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	targets := e.resolveHashesLocked(hashes)
	if len(targets) == 0 {
		return core.NewNotFoundError("torrent", strings.Join(hashes, ","))
	}
	maxPrio := len(e.state.Torrents)
	for _, h := range targets {
		rec := e.state.Torrents[h]
		switch action {
		case core.QueueTop:
			rec.Priority = 1
		case core.QueueBottom:
			rec.Priority = maxPrio
		case core.QueueUp:
			if rec.Priority > 1 {
				rec.Priority--
			}
		case core.QueueDown:
			rec.Priority++
		}
	}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) SetTorrentLimits(ctx context.Context, hashes []string, limits core.LimitOptions) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		if limits.DownloadLimit != nil {
			rec.DownloadLimit = *limits.DownloadLimit
		}
		if limits.UploadLimit != nil {
			rec.UploadLimit = *limits.UploadLimit
		}
		if limits.RatioLimit != nil {
			rec.RatioLimit = *limits.RatioLimit
		}
		if limits.SeedingTimeLimit != nil {
			rec.SeedingTimeLimit = *limits.SeedingTimeLimit
		}
		e.applyTorrentControls(t, rec)
		return nil
	})
}

func (e *NativeEngine) SetTorrentFlags(ctx context.Context, hashes []string, flags core.FlagOptions) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		if flags.Sequential != nil {
			rec.Sequential = *flags.Sequential
		}
		if flags.FirstLastPrio != nil {
			rec.FirstLastPrio = *flags.FirstLastPrio
		}
		if flags.ForceStart != nil {
			rec.ForceStart = *flags.ForceStart
			if *flags.ForceStart {
				rec.Stopped = false
			}
		}
		if flags.SuperSeeding != nil {
			rec.SuperSeeding = *flags.SuperSeeding
		}
		if flags.AutoTMM != nil {
			rec.AutoTMM = *flags.AutoTMM
		}
		e.applyTorrentControls(t, rec)
		return nil
	})
}

func (e *NativeEngine) ListCategories(ctx context.Context) ([]core.Category, error) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	out := make([]core.Category, 0, len(e.state.Categories))
	for _, c := range e.state.Categories {
		out = append(out, c)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	return out, nil
}

func (e *NativeEngine) CreateCategory(ctx context.Context, name, savePath string) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	if savePath == "" {
		savePath = filepath.Join(e.cfg.DownloadDir, name)
	}
	e.state.Categories[name] = core.Category{Name: name, SavePath: savePath}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) EditCategory(ctx context.Context, name, savePath string) error {
	return e.CreateCategory(ctx, name, savePath)
}

func (e *NativeEngine) RemoveCategories(ctx context.Context, names []string) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	for _, n := range names {
		delete(e.state.Categories, n)
	}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) SetCategory(ctx context.Context, hashes []string, category string) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		rec.Category = category
		return nil
	})
}

func (e *NativeEngine) ListTags(ctx context.Context) ([]string, error) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	out := append([]string(nil), e.state.Tags...)
	sort.Strings(out)
	return out, nil
}

func (e *NativeEngine) CreateTags(ctx context.Context, tags []string) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	for _, t := range tags {
		e.addGlobalTagLocked(t)
	}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) DeleteTags(ctx context.Context, tags []string) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	drop := make(map[string]bool, len(tags))
	for _, t := range tags {
		drop[t] = true
	}
	kept := make([]string, 0, len(e.state.Tags))
	for _, t := range e.state.Tags {
		if !drop[t] {
			kept = append(kept, t)
		}
	}
	e.state.Tags = kept
	for _, rec := range e.state.Torrents {
		rec.Tags = removeStrings(rec.Tags, drop)
	}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) AddTags(ctx context.Context, hashes []string, tags []string) error {
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		rec.Tags = dedupeStrings(append(rec.Tags, tags...))
		for _, tag := range tags {
			e.addGlobalTagLocked(tag)
		}
		return nil
	})
}

func (e *NativeEngine) RemoveTags(ctx context.Context, hashes []string, tags []string) error {
	drop := make(map[string]bool, len(tags))
	for _, t := range tags {
		drop[t] = true
	}
	return e.forEachTarget(hashes, func(t *torrent.Torrent, rec *persistedTorrent) error {
		rec.Tags = removeStrings(rec.Tags, drop)
		return nil
	})
}

func (e *NativeEngine) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	e.mu.RLock()
	defer e.mu.RUnlock()

	var dlSpeed, upSpeed, dlTotal, upTotal int64
	active := 0
	for h, rec := range e.state.Torrents {
		if !rec.Stopped {
			active++
		}
		if s := e.samples[h]; s != nil {
			dlSpeed += s.dlSpeed
			upSpeed += s.upSpeed
		}
		if t := e.torrents[h]; t != nil {
			st := t.Stats()
			dlTotal += st.BytesReadUsefulData.Int64()
			upTotal += st.BytesWrittenData.Int64()
		}
	}
	dhtNodes := 0
	for _, s := range e.client.DhtServers() {
		if st, ok := s.Stats().(interface{ GoodNodes() int }); ok {
			dhtNodes += st.GoodNodes()
		}
	}
	downLim, upLim := e.state.DownloadLimit, e.state.UploadLimit
	if e.state.AltSpeed {
		downLim, upLim = e.state.AltDownLimit, e.state.AltUpLimit
	}
	return &core.TransferStats{
		Profile:          e.cfg.ProfileName,
		BackendKind:      core.BackendNative,
		BackendVersion:   "bit-native/0.1 (anacrolix/torrent)",
		DownloadSpeed:    dlSpeed,
		UploadSpeed:      upSpeed,
		DownloadedTotal:  dlTotal,
		UploadedTotal:    upTotal,
		DownloadLimit:    downLim,
		UploadLimit:      upLim,
		AltSpeedEnabled:  e.state.AltSpeed,
		DHTNodes:         dhtNodes,
		ConnectionStatus: "connected",
		ActiveTorrents:   active,
		TotalTorrents:    len(e.state.Torrents),
	}, nil
}

func (e *NativeEngine) SetGlobalLimits(ctx context.Context, limits core.GlobalLimitOptions) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	if limits.DownloadLimit != nil {
		e.state.DownloadLimit = *limits.DownloadLimit
	}
	if limits.UploadLimit != nil {
		e.state.UploadLimit = *limits.UploadLimit
	}
	e.applyGlobalLimitersLocked()
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) ToggleAltSpeed(ctx context.Context) (bool, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.state.AltSpeed = !e.state.AltSpeed
	e.applyGlobalLimitersLocked()
	err := saveState(e.statePath, e.state)
	return e.state.AltSpeed, err
}

func (e *NativeEngine) BanPeers(ctx context.Context, peers []string) error {
	e.appendLog("info", fmt.Sprintf("recorded peer ban request for %d peers", len(peers)))
	return nil
}

func (e *NativeEngine) GetPreferences(ctx context.Context) (map[string]any, error) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	out := map[string]any{
		"save_path":      e.cfg.DownloadDir,
		"download_limit": e.state.DownloadLimit,
		"upload_limit":   e.state.UploadLimit,
		"alt_down_limit": e.state.AltDownLimit,
		"alt_up_limit":   e.state.AltUpLimit,
		"alt_speed":      e.state.AltSpeed,
		"listen_port":    e.client.LocalPort(),
		"pt_guard":       e.cfg.EnforcePTGuard,
	}
	for k, v := range e.state.Preferences {
		out[k] = v
	}
	return out, nil
}

func (e *NativeEngine) SetPreferences(ctx context.Context, prefs map[string]any) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	for k, v := range prefs {
		e.state.Preferences[k] = v
	}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) GetLogs(ctx context.Context, limit int) ([]core.LogEntry, error) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	if limit <= 0 || limit >= len(e.logs) {
		return append([]core.LogEntry(nil), e.logs...), nil
	}
	return append([]core.LogEntry(nil), e.logs[len(e.logs)-limit:]...), nil
}

// StreamURL returns an HTTP Range streaming URL when served by bit daemon.
func (e *NativeEngine) StreamURL(ctx context.Context, hash string, fileIndex int) (string, error) {
	if _, _, err := e.getHandle(hash); err != nil {
		return "", err
	}
	base := strings.TrimRight(e.cfg.StreamBaseURL, "/")
	if base == "" {
		return "", &core.AppError{Code: core.ErrCodeDaemonUnreachable, Message: "streaming requires running `bit daemon`"}
	}
	return fmt.Sprintf("%s/api/v1/stream/%s/%d", base, strings.ToLower(hash), fileIndex), nil
}

// OpenFileReader returns a seekable streaming reader for a torrent file (used by HTTP Range streaming).
func (e *NativeEngine) OpenFileReader(hash string, fileIndex int) (torrent.Reader, string, int64, error) {
	t, _, err := e.getHandle(hash)
	if err != nil {
		return nil, "", 0, err
	}
	if t.Info() == nil {
		return nil, "", 0, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "metadata not ready yet"}
	}
	files := t.Files()
	if fileIndex < 0 || fileIndex >= len(files) {
		return nil, "", 0, core.NewNotFoundError("file", fmt.Sprintf("%d", fileIndex))
	}
	f := files[fileIndex]
	r := f.NewReader()
	r.SetResponsive()
	return r, filepath.Base(f.Path()), f.Length(), nil
}

func (e *NativeEngine) applyTorrentControls(t *torrent.Torrent, rec *persistedTorrent) {
	if rec.Stopped {
		t.DisallowDataDownload()
		t.DisallowDataUpload()
	} else {
		t.AllowDataDownload()
		t.AllowDataUpload()
		if t.Info() != nil {
			t.DownloadAll()
			// Re-apply saved per-file priorities after DownloadAll.
			files := t.Files()
			for idx, p := range rec.FilePriorities {
				if idx >= 0 && idx < len(files) {
					files[idx].SetPriority(mapToAnacrolixPrio(core.FilePriority(p)))
				}
			}
			// Prioritize boundary pieces when first-last piece priority is requested.
			if rec.FirstLastPrio && t.NumPieces() > 0 {
				t.Piece(0).SetPriority(types.PiecePriorityHigh)
				t.Piece(t.NumPieces() - 1).SetPriority(types.PiecePriorityHigh)
			}
		} else {
			go func(tr *torrent.Torrent, r *persistedTorrent) {
				select {
				case <-tr.GotInfo():
					e.mu.RLock()
					stopped := r.Stopped
					e.mu.RUnlock()
					if !stopped {
						tr.DownloadAll()
					}
				case <-e.stopCh:
				}
			}(t, rec)
		}
	}

	t.SetSuperSeeding(rec.SuperSeeding)

	var downLim, upLim *rate.Limiter
	if rec.DownloadLimit > 0 {
		downLim = rate.NewLimiter(rate.Limit(rec.DownloadLimit), maxInt(int(rec.DownloadLimit), 64*1024))
	}
	if rec.UploadLimit > 0 {
		upLim = rate.NewLimiter(rate.Limit(rec.UploadLimit), maxInt(int(rec.UploadLimit), 64*1024))
	}
	t.SetRateLimiters(downLim, upLim)
}

func (e *NativeEngine) applyGlobalLimitersLocked() {
	down := e.state.DownloadLimit
	up := e.state.UploadLimit
	if e.state.AltSpeed {
		down = e.state.AltDownLimit
		up = e.state.AltUpLimit
	}
	if down > 0 {
		e.downLimiter.SetLimit(rate.Limit(down))
		e.downLimiter.SetBurst(maxInt(int(down), 64*1024))
	} else {
		e.downLimiter.SetLimit(rate.Inf)
		e.downLimiter.SetBurst(1 << 20)
	}
	if up > 0 {
		e.upLimiter.SetLimit(rate.Limit(up))
		e.upLimiter.SetBurst(maxInt(int(up), 64*1024))
	} else {
		e.upLimiter.SetLimit(rate.Inf)
		e.upLimiter.SetBurst(1 << 20)
	}
}

func (e *NativeEngine) restorePersistedTorrents() {
	for h, rec := range e.state.Torrents {
		var spec *torrent.TorrentSpec
		var err error
		if rec.TorrentFile != "" {
			if raw, rErr := os.ReadFile(rec.TorrentFile); rErr == nil {
				if mi, miErr := metainfo.Load(bytes.NewReader(raw)); miErr == nil {
					spec, err = torrent.TorrentSpecFromMetaInfoErr(mi)
				}
			}
		}
		if spec == nil && strings.HasPrefix(strings.ToLower(rec.Source), "magnet:?") {
			spec, err = torrent.TorrentSpecFromMagnetUri(rec.Source)
		}
		if err != nil || spec == nil {
			continue
		}
		if rec.SavePath != "" {
			_ = os.MkdirAll(rec.SavePath, 0o755)
			spec.Storage = storage.NewFile(rec.SavePath)
		}
		t, _, addErr := e.client.AddTorrentSpec(spec)
		if addErr != nil {
			continue
		}
		if len(rec.ExtraTrackers) > 0 {
			t.AddTrackers(rec.ExtraTrackers)
		}
		e.torrents[h] = t
		e.applyTorrentControls(t, rec)
	}
}

func (e *NativeEngine) maintenanceLoop() {
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()

	for {
		select {
		case <-e.stopCh:
			return
		case now := <-ticker.C:
			e.sampleRatesAndEnforceLimits(now)
		}
	}
}

func (e *NativeEngine) sampleRatesAndEnforceLimits(now time.Time) {
	e.mu.Lock()
	defer e.mu.Unlock()

	dirty := false
	for h, t := range e.torrents {
		rec := e.state.Torrents[h]
		if rec == nil {
			continue
		}
		st := t.Stats()
		readBytes := st.BytesReadUsefulData.Int64()
		writtenBytes := st.BytesWrittenData.Int64()
		prev := e.samples[h]
		if prev == nil {
			e.samples[h] = &speedSample{readBytes: readBytes, writtenBytes: writtenBytes, sampledAt: now}
		} else {
			dt := now.Sub(prev.sampledAt).Seconds()
			if dt > 0 {
				dl := int64(float64(readBytes-prev.readBytes) / dt)
				up := int64(float64(writtenBytes-prev.writtenBytes) / dt)
				if dl < 0 {
					dl = 0
				}
				if up < 0 {
					up = 0
				}
				prev.dlSpeed = dl
				prev.upSpeed = up
				prev.readBytes = readBytes
				prev.writtenBytes = writtenBytes
				prev.sampledAt = now
			}
		}

		// Track completion timestamp, seeding time, and enforce share limits.
		if t.Info() != nil && t.BytesMissing() == 0 {
			if rec.CompletedAt == 0 {
				rec.CompletedAt = now.Unix()
				dirty = true
			}
			if !rec.Stopped {
				rec.SeedingSeconds++
				ratio := 0.0
				if t.Length() > 0 {
					ratio = float64(writtenBytes) / float64(t.Length())
				}
				hitRatio := rec.RatioLimit > 0 && ratio >= rec.RatioLimit
				hitTime := rec.SeedingTimeLimit > 0 && rec.SeedingSeconds >= rec.SeedingTimeLimit*60
				if hitRatio || hitTime {
					rec.Stopped = true
					t.DisallowDataDownload()
					t.DisallowDataUpload()
					dirty = true
				}
			}
		}
	}
	if dirty {
		_ = saveState(e.statePath, e.state)
	}
}

func (e *NativeEngine) snapshotTorrent(t *torrent.Torrent, rec *persistedTorrent, s *speedSample) core.Torrent {
	st := t.Stats()
	var size, completed, missing int64
	if t.Info() != nil {
		size = t.Length()
		completed = t.BytesCompleted()
		missing = t.BytesMissing()
	}
	prog := 0.0
	if size > 0 {
		prog = float64(completed) / float64(size)
	}
	var dlSpeed, upSpeed int64
	if s != nil {
		dlSpeed = s.dlSpeed
		upSpeed = s.upSpeed
	}
	eta := int64(-1)
	if missing == 0 {
		eta = 0
	} else if dlSpeed > 0 {
		eta = missing / dlSpeed
	}

	uploaded := st.BytesWrittenData.Int64()
	ratio := 0.0
	if completed > 0 {
		ratio = float64(uploaded) / float64(completed)
	}

	state := core.StateDownloading
	switch {
	case rec.Stopped:
		state = core.StateStopped
	case t.Info() == nil:
		state = core.StateMetadata
	case missing == 0:
		if upSpeed > 0 {
			state = core.StateSeeding
		} else {
			state = core.StateStalledUP
		}
	case dlSpeed == 0:
		state = core.StateStalledDL
	}

	name := rec.Name
	if name == "" {
		name = t.Name()
	}

	primaryTracker := ""
	mi := t.Metainfo()
	tiers := mi.UpvertedAnnounceList()
	if len(tiers) > 0 && len(tiers[0]) > 0 {
		primaryTracker = core.RedactURL(tiers[0][0])
	}

	return core.Torrent{
		Profile:          e.cfg.ProfileName,
		BackendKind:      core.BackendNative,
		Hash:             rec.Hash,
		Name:             name,
		State:            state,
		RawState:         string(state),
		Progress:         prog,
		Size:             size,
		TotalSize:        size,
		Downloaded:       completed,
		Uploaded:         uploaded,
		DownloadSpeed:    dlSpeed,
		UploadSpeed:      upSpeed,
		Ratio:            ratio,
		ETA:              eta,
		NumSeeds:         st.ConnectedSeeders,
		NumLeeches:       maxInt(st.ActivePeers-st.ConnectedSeeders, 0),
		TotalSeeds:       st.TotalPeers,
		Priority:         rec.Priority,
		Category:         rec.Category,
		Tags:             append([]string(nil), rec.Tags...),
		SavePath:         rec.SavePath,
		ContentPath:      filepath.Join(rec.SavePath, name),
		Tracker:          primaryTracker,
		Private:          rec.Private,
		Sequential:       rec.Sequential,
		FirstLastPrio:    rec.FirstLastPrio,
		ForceStart:       rec.ForceStart,
		SuperSeeding:     rec.SuperSeeding,
		AutoTMM:          rec.AutoTMM,
		DownloadLimit:    rec.DownloadLimit,
		UploadLimit:      rec.UploadLimit,
		RatioLimit:       rec.RatioLimit,
		SeedingTimeLimit: rec.SeedingTimeLimit,
		SeedingTime:      rec.SeedingSeconds,
		AddedAt:          rec.AddedAt,
		CompletedAt:      rec.CompletedAt,
		Comment:          rec.Comment,
	}
}

func (e *NativeEngine) getHandle(hash string) (*torrent.Torrent, *persistedTorrent, error) {
	key := strings.ToLower(hash)
	e.mu.RLock()
	defer e.mu.RUnlock()
	t := e.torrents[key]
	rec := e.state.Torrents[key]
	if t == nil || rec == nil {
		return nil, nil, core.NewNotFoundError("torrent", hash)
	}
	return t, rec, nil
}

func (e *NativeEngine) forEachTarget(hashes []string, fn func(t *torrent.Torrent, rec *persistedTorrent) error) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	targets := e.resolveHashesLocked(hashes)
	if len(targets) == 0 {
		return core.NewNotFoundError("torrent", strings.Join(hashes, ","))
	}
	for _, h := range targets {
		if err := fn(e.torrents[h], e.state.Torrents[h]); err != nil {
			return err
		}
	}
	return saveState(e.statePath, e.state)
}

func (e *NativeEngine) resolveHashesLocked(hashes []string) []string {
	if len(hashes) == 1 && strings.EqualFold(hashes[0], "all") {
		out := make([]string, 0, len(e.state.Torrents))
		for h := range e.state.Torrents {
			out = append(out, h)
		}
		return out
	}
	out := make([]string, 0, len(hashes))
	for _, h := range hashes {
		key := strings.ToLower(h)
		if _, ok := e.state.Torrents[key]; ok {
			out = append(out, key)
			continue
		}
		// Allow short prefix lookup for agent convenience.
		if len(key) >= 6 {
			for full := range e.state.Torrents {
				if strings.HasPrefix(full, key) {
					out = append(out, full)
					break
				}
			}
		}
	}
	return out
}

func (e *NativeEngine) addGlobalTagLocked(tag string) {
	tag = strings.TrimSpace(tag)
	if tag == "" {
		return
	}
	for _, existing := range e.state.Tags {
		if existing == tag {
			return
		}
	}
	e.state.Tags = append(e.state.Tags, tag)
}

func (e *NativeEngine) appendLog(level, msg string) {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.nextLogID++
	e.logs = append(e.logs, core.LogEntry{
		ID:        e.nextLogID,
		Timestamp: time.Now().Unix(),
		Level:     level,
		Message:   core.RedactString(msg),
	})
	if len(e.logs) > 500 {
		e.logs = e.logs[len(e.logs)-500:]
	}
}

func generatePeerID() string {
	var rnd [6]byte
	_, _ = rand.Read(rnd[:])
	return "-BT0100-" + hex.EncodeToString(rnd[:])
}

func fetchURLBytes(ctx context.Context, rawURL string) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, rawURL, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", "bit/0.1")
	resp, err := (&http.Client{Timeout: 30 * time.Second}).Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return nil, fmt.Errorf("download torrent URL returned HTTP %d", resp.StatusCode)
	}
	return io.ReadAll(io.LimitReader(resp.Body, 25<<20))
}

func mapToAnacrolixPrio(p core.FilePriority) types.PiecePriority {
	switch p {
	case core.PrioritySkip:
		return types.PiecePriorityNone
	case core.PriorityHigh:
		return types.PiecePriorityHigh
	case core.PriorityMax:
		return types.PiecePriorityNow
	default:
		return types.PiecePriorityNormal
	}
}

func mapFromAnacrolixPrio(p types.PiecePriority) core.FilePriority {
	switch p {
	case types.PiecePriorityNone:
		return core.PrioritySkip
	case types.PiecePriorityHigh:
		return core.PriorityHigh
	case types.PiecePriorityNow, types.PiecePriorityNext:
		return core.PriorityMax
	default:
		return core.PriorityNormal
	}
}

func matchesFilter(t core.Torrent, f core.ListFilter) bool {
	if f.Category != "" && !strings.EqualFold(t.Category, f.Category) {
		return false
	}
	if f.Tag != "" {
		found := false
		for _, tag := range t.Tags {
			if strings.EqualFold(tag, f.Tag) {
				found = true
				break
			}
		}
		if !found {
			return false
		}
	}
	if f.Query != "" && !strings.Contains(strings.ToLower(t.Name), strings.ToLower(f.Query)) {
		return false
	}
	if f.State != "" && !strings.EqualFold(f.State, "all") {
		st := strings.ToLower(f.State)
		switch st {
		case "active":
			if t.DownloadSpeed == 0 && t.UploadSpeed == 0 {
				return false
			}
		case "completed", "seeding":
			if t.Progress < 1.0 {
				return false
			}
		case "downloading":
			if t.Progress >= 1.0 || t.State == core.StateStopped || t.State == core.StatePaused {
				return false
			}
		case "stopped", "paused":
			if t.State != core.StateStopped && t.State != core.StatePaused {
				return false
			}
		default:
			if string(t.State) != st {
				return false
			}
		}
	}
	return true
}

func sortTorrents(items []core.Torrent, field string, reverse bool) {
	less := func(i, j int) bool {
		switch strings.ToLower(field) {
		case "size":
			return items[i].Size < items[j].Size
		case "progress":
			return items[i].Progress < items[j].Progress
		case "ratio":
			return items[i].Ratio < items[j].Ratio
		case "dl_speed", "download_speed":
			return items[i].DownloadSpeed < items[j].DownloadSpeed
		case "up_speed", "upload_speed":
			return items[i].UploadSpeed < items[j].UploadSpeed
		case "added_at", "added_on":
			return items[i].AddedAt < items[j].AddedAt
		case "priority":
			return items[i].Priority < items[j].Priority
		default:
			return strings.ToLower(items[i].Name) < strings.ToLower(items[j].Name)
		}
	}
	sort.Slice(items, func(i, j int) bool {
		if reverse {
			return less(j, i)
		}
		return less(i, j)
	})
}

func dedupeStrings(in []string) []string {
	seen := make(map[string]bool, len(in))
	out := make([]string, 0, len(in))
	for _, s := range in {
		s = strings.TrimSpace(s)
		if s == "" || seen[s] {
			continue
		}
		seen[s] = true
		out = append(out, s)
	}
	return out
}

func removeStrings(in []string, drop map[string]bool) []string {
	out := make([]string, 0, len(in))
	for _, s := range in {
		if !drop[s] {
			out = append(out, s)
		}
	}
	return out
}

func maxInt(a, b int) int {
	if a > b {
		return a
	}
	return b
}

func minInt(a, b int) int {
	if a < b {
		return a
	}
	return b
}
