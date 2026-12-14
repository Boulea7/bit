package router

import (
	"context"
	"fmt"
	"net/url"
	"os"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/Boulea7/bit/internal/adapters/aria2"
	"github.com/Boulea7/bit/internal/adapters/deluge"
	"github.com/Boulea7/bit/internal/adapters/qbittorrent"
	"github.com/Boulea7/bit/internal/adapters/rqbit"
	"github.com/Boulea7/bit/internal/adapters/rtorrent"
	"github.com/Boulea7/bit/internal/adapters/transmission"
	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/daemon"
	"github.com/Boulea7/bit/internal/ptguard"
	"github.com/Boulea7/bit/internal/torrentmeta"
)

// ProfileHealth summarizes connectivity and capability metadata for one configured backend.
type ProfileHealth struct {
	Name          string              `json:"name"`
	Kind          core.BackendKind    `json:"kind"`
	Default       bool                `json:"default"`
	PTWhitelisted bool                `json:"pt_whitelisted"`
	Reachable     bool                `json:"reachable"`
	Version       string              `json:"version,omitempty"`
	Error         string              `json:"error,omitempty"`
	Capabilities  core.Capabilities   `json:"capabilities"`
	Stats         *core.TransferStats `json:"stats,omitempty"`
}

// DeletePreview reports impact and protected-tag warnings before removing torrents.
type DeletePreview struct {
	Profile     string         `json:"profile"`
	DeleteFiles bool           `json:"delete_files"`
	Targets     []core.Torrent `json:"targets"`
	Protected   []string       `json:"protected,omitempty"`
	Warnings    []string       `json:"warnings,omitempty"`
}

// Manager coordinates multiple BitTorrent backend profiles, intelligent routing, and safety checks.
type Manager struct {
	cfg      *config.Config
	mu       sync.Mutex
	backends map[string]core.Backend
}

// NewManager creates a multi-backend manager from cfg.
func NewManager(cfg *config.Config) *Manager {
	if cfg == nil {
		cfg = config.Default()
	}
	return &Manager{
		cfg:      cfg,
		backends: make(map[string]core.Backend),
	}
}

// Config exposes the active configuration.
func (m *Manager) Config() *config.Config {
	return m.cfg
}

// RegisterBackend injects a pre-built backend instance (used in tests or embedded daemon mode).
func (m *Manager) RegisterBackend(name string, b core.Backend) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.backends[name] = b
}

// ProfileNames returns configured profile names in sorted order.
func (m *Manager) ProfileNames() []string {
	names := make([]string, 0, len(m.cfg.Profiles))
	for k := range m.cfg.Profiles {
		names = append(names, k)
	}
	sort.Strings(names)
	return names
}

// ResolveProfile returns profileName if non-empty, else cfg.DefaultProfile.
func (m *Manager) ResolveProfile(profileName string) string {
	if strings.TrimSpace(profileName) != "" {
		return strings.TrimSpace(profileName)
	}
	return m.cfg.DefaultProfile
}

// Backend returns (or lazily initializes) the core.Backend for profileName.
func (m *Manager) Backend(profileName string) (core.Backend, error) {
	name := m.ResolveProfile(profileName)
	m.mu.Lock()
	defer m.mu.Unlock()
	if existing, ok := m.backends[name]; ok {
		return existing, nil
	}
	prof, ok := m.cfg.Profiles[name]
	if !ok {
		return nil, core.NewNotFoundError("profile", name)
	}
	b, err := buildBackend(name, prof, m.cfg.Daemon)
	if err != nil {
		return nil, err
	}
	m.backends[name] = b
	return b, nil
}

// AddTorrentSmart inspects metadata, evaluates routing rules and PT guardrails, and adds the torrent.
func (m *Manager) AddTorrentSmart(ctx context.Context, requestedProfile string, opts core.AddOptions) (*core.AddResult, error) {
	meta := inspectAddOptions(&opts)

	targetProfile := strings.TrimSpace(requestedProfile)
	routedBy := "explicit"
	var matchedRule *config.RoutingRule

	if targetProfile == "" {
		if rule := m.matchRoutingRule(meta, opts); rule != nil {
			targetProfile = rule.TargetProfile
			routedBy = "rule:" + rule.Name
			matchedRule = rule
		} else if meta != nil && (meta.Private || meta.ContainsPasskey) {
			// Automatically steer private torrents to the highest-priority PT-whitelisted backend.
			if wl := m.cfg.WhitelistedProfileNames(); len(wl) > 0 {
				targetProfile = wl[0]
				routedBy = "auto-pt-whitelist"
			} else {
				targetProfile = m.cfg.DefaultProfile
				routedBy = "default"
			}
		} else {
			targetProfile = m.cfg.DefaultProfile
			routedBy = "default"
		}
	}

	decision, err := ptguard.EvaluateAdd(m.cfg, targetProfile, meta, opts.AllowPrivateNative)
	if err != nil {
		return nil, err
	}

	if matchedRule != nil {
		if opts.SavePath == "" && matchedRule.SavePath != "" {
			opts.SavePath = matchedRule.SavePath
		}
		if opts.Category == "" && matchedRule.AssignCategory != "" {
			opts.Category = matchedRule.AssignCategory
		}
		if len(matchedRule.AssignTags) > 0 {
			opts.Tags = append(opts.Tags, matchedRule.AssignTags...)
		}
		if opts.Preallocate == nil && matchedRule.Preallocate != nil {
			opts.Preallocate = matchedRule.Preallocate
		}
	}
	if opts.SavePath == "" {
		if prof, ok := m.cfg.Profiles[targetProfile]; ok && prof.SavePath != "" {
			opts.SavePath = prof.SavePath
		}
	}

	backend, err := m.Backend(targetProfile)
	if err != nil {
		return nil, err
	}
	res, err := backend.AddTorrent(ctx, opts)
	if err != nil {
		return nil, err
	}
	if res.Hash == "" && meta != nil {
		res.Hash = meta.InfoHashV1
	}
	if res.Name == "" && meta != nil {
		res.Name = meta.Name
	}
	res.Profile = targetProfile
	res.BackendKind = backend.Kind()
	res.RoutedBy = routedBy
	if meta != nil {
		res.Private = meta.Private || meta.ContainsPasskey
	}
	res.Warnings = append(res.Warnings, decision.Warnings...)
	return res, nil
}

// ListTorrents queries one profile or aggregates across all profiles when profileName == "all".
func (m *Manager) ListTorrents(ctx context.Context, profileName string, filter core.ListFilter) ([]core.Torrent, map[string]string, error) {
	if !strings.EqualFold(profileName, "all") {
		b, err := m.Backend(profileName)
		if err != nil {
			return nil, nil, err
		}
		items, err := b.ListTorrents(ctx, filter)
		return items, nil, err
	}

	names := m.ProfileNames()
	var (
		mu     sync.Mutex
		wg     sync.WaitGroup
		merged []core.Torrent
		errs   = make(map[string]string)
	)
	for _, name := range names {
		pName := name
		wg.Add(1)
		go func() {
			defer wg.Done()
			b, err := m.Backend(pName)
			if err != nil {
				mu.Lock()
				errs[pName] = core.RedactString(err.Error())
				mu.Unlock()
				return
			}
			items, err := b.ListTorrents(ctx, filter)
			mu.Lock()
			defer mu.Unlock()
			if err != nil {
				errs[pName] = core.RedactString(err.Error())
				return
			}
			merged = append(merged, items...)
		}()
	}
	wg.Wait()
	if filter.Limit > 0 && len(merged) > filter.Limit {
		merged = merged[:filter.Limit]
	}
	if len(errs) == 0 {
		errs = nil
	}
	return merged, errs, nil
}

// Doctor pings every configured profile concurrently and returns health + capability reports.
func (m *Manager) Doctor(ctx context.Context) []ProfileHealth {
	names := m.ProfileNames()
	results := make([]ProfileHealth, len(names))
	var wg sync.WaitGroup
	for i, name := range names {
		idx := i
		pName := name
		prof := m.cfg.Profiles[pName]
		wg.Add(1)
		go func() {
			defer wg.Done()
			h := ProfileHealth{
				Name:          pName,
				Kind:          prof.Kind,
				Default:       pName == m.cfg.DefaultProfile,
				PTWhitelisted: prof.IsPTWhitelisted(),
			}
			b, err := m.Backend(pName)
			if err != nil {
				h.Error = core.RedactString(err.Error())
				results[idx] = h
				return
			}
			h.Capabilities = b.Capabilities()
			stats, err := b.Ping(ctx)
			if err != nil {
				h.Error = core.RedactString(err.Error())
			} else {
				h.Reachable = true
				h.Version = stats.BackendVersion
				h.Stats = stats
			}
			results[idx] = h
		}()
	}
	wg.Wait()
	return results
}

// PreviewDelete evaluates target torrents and flags H&R / protected tags before removal.
func (m *Manager) PreviewDelete(ctx context.Context, profileName string, hashes []string, deleteFiles bool) (*DeletePreview, error) {
	name := m.ResolveProfile(profileName)
	b, err := m.Backend(name)
	if err != nil {
		return nil, err
	}
	targets, err := b.ListTorrents(ctx, core.ListFilter{Hashes: hashes})
	if err != nil {
		return nil, err
	}
	protectedSet := make(map[string]bool, len(m.cfg.Safety.ProtectedTags))
	for _, tag := range m.cfg.Safety.ProtectedTags {
		protectedSet[strings.ToLower(tag)] = true
	}

	preview := &DeletePreview{
		Profile:     name,
		DeleteFiles: deleteFiles,
		Targets:     targets,
	}
	for _, t := range targets {
		for _, tag := range t.Tags {
			if protectedSet[strings.ToLower(tag)] {
				preview.Protected = append(preview.Protected, fmt.Sprintf("%s (%s: tag %q)", t.Name, t.Hash[:minInt(8, len(t.Hash))], tag))
			}
		}
		if t.Private && t.Ratio < 1.0 && t.SeedingTime < 72*3600 {
			preview.Warnings = append(preview.Warnings, fmt.Sprintf("private torrent %q has ratio %.2f and seeding time %dh; deleting early may trigger H&R", t.Name, t.Ratio, t.SeedingTime/3600))
		}
	}
	return preview, nil
}

// PlanCrossSeed inspects torrents and verifies safety preconditions for hardlink cross-seeding.
func (m *Manager) PlanCrossSeed(ctx context.Context, profileName string) ([]core.CrossSeedCandidate, error) {
	items, _, err := m.ListTorrents(ctx, profileName, core.ListFilter{})
	if err != nil {
		return nil, err
	}
	out := make([]core.CrossSeedCandidate, 0, len(items))
	for _, t := range items {
		cand := core.CrossSeedCandidate{
			SourceProfile: t.Profile,
			SourceHash:    t.Hash,
			Name:          t.Name,
			Size:          t.Size,
			SavePath:      t.SavePath,
			ContentPath:   t.ContentPath,
			Ready:         true,
		}
		if t.Progress < 1.0 {
			cand.Ready = false
			cand.Blockers = append(cand.Blockers, fmt.Sprintf("torrent is incomplete (%.1f%%); never hardlink cross-seed incomplete torrents due to piece-boundary corruption risk", t.Progress*100))
		}
		if t.SavePath == "" {
			cand.Ready = false
			cand.Blockers = append(cand.Blockers, "save path unavailable from backend")
		}
		if cand.Ready {
			cand.RecommendedStep = "1) hardlink content into target tracker folder on same filesystem; 2) add target .torrent with --paused; 3) run `bit recheck` and verify 100% before starting"
		} else {
			cand.RecommendedStep = "wait for 100% completion and recheck before cross-seeding"
		}
		out = append(out, cand)
	}
	return out, nil
}

func (m *Manager) matchRoutingRule(meta *core.TorrentMeta, opts core.AddOptions) *config.RoutingRule {
	for i := range m.cfg.RoutingRules {
		r := &m.cfg.RoutingRules[i]
		if r.Private != nil {
			isPriv := meta != nil && (meta.Private || meta.ContainsPasskey)
			if isPriv != *r.Private {
				continue
			}
		}
		if r.IsBDMV != nil {
			isBD := meta != nil && (meta.IsBDMV || meta.IsBDISO)
			if isBD != *r.IsBDMV {
				continue
			}
		}
		if r.MinSizeBytes > 0 {
			if meta == nil || meta.TotalSize < r.MinSizeBytes {
				continue
			}
		}
		if r.Category != "" && !strings.EqualFold(opts.Category, r.Category) {
			continue
		}
		if len(r.TrackerDomains) > 0 {
			if !metaMatchesTrackerDomain(meta, r.TrackerDomains) {
				continue
			}
		}
		return r
	}
	return nil
}

func metaMatchesTrackerDomain(meta *core.TorrentMeta, domains []string) bool {
	if meta == nil {
		return false
	}
	urls := make([]string, 0)
	if meta.Announce != "" {
		urls = append(urls, meta.Announce)
	}
	for _, tier := range meta.AnnounceList {
		urls = append(urls, tier...)
	}
	for _, raw := range urls {
		u, err := url.Parse(raw)
		if err != nil {
			continue
		}
		host := strings.ToLower(u.Hostname())
		for _, dom := range domains {
			d := strings.ToLower(strings.TrimSpace(dom))
			if host == d || strings.HasSuffix(host, "."+d) {
				return true
			}
		}
	}
	return false
}

func inspectAddOptions(opts *core.AddOptions) *core.TorrentMeta {
	if len(opts.TorrentBytes) > 0 {
		m, _ := torrentmeta.InspectBytes(opts.TorrentBytes)
		return m
	}
	src := strings.TrimSpace(opts.Source)
	if src == "" {
		return nil
	}
	if strings.HasPrefix(strings.ToLower(src), "magnet:?") {
		m, _ := torrentmeta.ParseMagnet(src)
		return m
	}
	if _, err := os.Stat(src); err == nil {
		if raw, rErr := os.ReadFile(src); rErr == nil {
			opts.TorrentBytes = raw
			m, _ := torrentmeta.InspectBytes(raw)
			return m
		}
	}
	return nil
}

func buildBackend(name string, prof config.ProfileConfig, dcfg config.DaemonConfig) (core.Backend, error) {
	timeout := time.Duration(prof.TimeoutSec) * time.Second
	switch prof.Kind {
	case core.BackendNative:
		u := prof.URL
		if u == "" {
			u = "http://" + dcfg.ListenAddr
		}
		tok := prof.Token
		if tok == "" {
			tok = dcfg.AuthToken
		}
		return daemon.NewClient(name, u, tok, timeout), nil
	case core.BackendQBittorrent:
		return qbittorrent.New(qbittorrent.Options{
			Profile:     name,
			BaseURL:     prof.URL,
			Username:    prof.Username,
			Password:    prof.Password,
			BearerToken: prof.Token,
			Timeout:     timeout,
			InsecureTLS: prof.InsecureTLS,
		})
	case core.BackendTransmission:
		return transmission.New(transmission.Options{
			Profile:     name,
			BaseURL:     prof.URL,
			Username:    prof.Username,
			Password:    prof.Password,
			Timeout:     timeout,
			InsecureTLS: prof.InsecureTLS,
		})
	case core.BackendDeluge:
		return deluge.New(deluge.Options{
			Profile:     name,
			BaseURL:     prof.URL,
			Password:    prof.Password,
			Timeout:     timeout,
			InsecureTLS: prof.InsecureTLS,
		})
	case core.BackendRTorrent:
		return rtorrent.New(rtorrent.Options{
			Profile:     name,
			BaseURL:     prof.URL,
			Username:    prof.Username,
			Password:    prof.Password,
			Timeout:     timeout,
			InsecureTLS: prof.InsecureTLS,
		})
	case core.BackendRqbit:
		return rqbit.New(rqbit.Options{
			Profile:     name,
			BaseURL:     prof.URL,
			Username:    prof.Username,
			Password:    prof.Password,
			Timeout:     timeout,
			InsecureTLS: prof.InsecureTLS,
		})
	case core.BackendAria2:
		return aria2.New(aria2.Options{
			Profile:     name,
			BaseURL:     prof.URL,
			Secret:      prof.Token,
			Timeout:     timeout,
			InsecureTLS: prof.InsecureTLS,
		})
	default:
		return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown backend kind: " + string(prof.Kind)}
	}
}

func minInt(a, b int) int {
	if a < b {
		return a
	}
	return b
}
