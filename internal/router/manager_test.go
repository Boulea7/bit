package router

import (
	"context"
	"os"
	"path/filepath"
	"testing"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/engine"
	"github.com/Boulea7/bit/internal/torrentmeta"
)

type stubWhitelistedBackend struct {
	name     string
	kind     core.BackendKind
	added    []core.AddOptions
	torrents []core.Torrent
}

func (s *stubWhitelistedBackend) Name() string           { return s.name }
func (s *stubWhitelistedBackend) Kind() core.BackendKind { return s.kind }
func (s *stubWhitelistedBackend) Capabilities() core.Capabilities {
	return core.Capabilities{PTWhitelisted: true}
}
func (s *stubWhitelistedBackend) Ping(ctx context.Context) (*core.TransferStats, error) {
	return &core.TransferStats{Profile: s.name, BackendKind: s.kind, BackendVersion: "stub/1.0"}, nil
}
func (s *stubWhitelistedBackend) ListTorrents(ctx context.Context, f core.ListFilter) ([]core.Torrent, error) {
	return s.torrents, nil
}
func (s *stubWhitelistedBackend) GetTorrent(ctx context.Context, h string) (*core.Torrent, error) {
	return nil, core.NewNotFoundError("torrent", h)
}
func (s *stubWhitelistedBackend) AddTorrent(ctx context.Context, opts core.AddOptions) (*core.AddResult, error) {
	s.added = append(s.added, opts)
	return &core.AddResult{Profile: s.name, BackendKind: s.kind, Hash: "1234567890abcdef1234567890abcdef12345678"}, nil
}
func (s *stubWhitelistedBackend) StartTorrents(context.Context, []string) error        { return nil }
func (s *stubWhitelistedBackend) StopTorrents(context.Context, []string) error         { return nil }
func (s *stubWhitelistedBackend) RemoveTorrents(context.Context, []string, bool) error { return nil }
func (s *stubWhitelistedBackend) RecheckTorrents(context.Context, []string) error      { return nil }
func (s *stubWhitelistedBackend) ReannounceTorrents(context.Context, []string) error   { return nil }
func (s *stubWhitelistedBackend) GetFiles(context.Context, string) ([]core.TorrentFile, error) {
	return nil, nil
}
func (s *stubWhitelistedBackend) SetFilePriority(context.Context, string, []int, core.FilePriority) error {
	return nil
}
func (s *stubWhitelistedBackend) GetTrackers(context.Context, string) ([]core.Tracker, error) {
	return nil, nil
}
func (s *stubWhitelistedBackend) GetPeers(context.Context, string) ([]core.Peer, error) {
	return nil, nil
}
func (s *stubWhitelistedBackend) GetPieceStates(context.Context, string) ([]int, error) {
	return nil, nil
}
func (s *stubWhitelistedBackend) AddTrackers(context.Context, string, []string) error { return nil }
func (s *stubWhitelistedBackend) EditTracker(context.Context, string, string, string) error {
	return nil
}
func (s *stubWhitelistedBackend) RemoveTrackers(context.Context, string, []string) error { return nil }
func (s *stubWhitelistedBackend) SetLocation(context.Context, []string, string) error    { return nil }
func (s *stubWhitelistedBackend) RenameTorrent(context.Context, string, string) error    { return nil }
func (s *stubWhitelistedBackend) RenameFile(context.Context, string, string, string) error {
	return nil
}
func (s *stubWhitelistedBackend) SetQueuePriority(context.Context, []string, core.QueueAction) error {
	return nil
}
func (s *stubWhitelistedBackend) SetTorrentLimits(context.Context, []string, core.LimitOptions) error {
	return nil
}
func (s *stubWhitelistedBackend) SetTorrentFlags(context.Context, []string, core.FlagOptions) error {
	return nil
}
func (s *stubWhitelistedBackend) ListCategories(context.Context) ([]core.Category, error) {
	return nil, nil
}
func (s *stubWhitelistedBackend) CreateCategory(context.Context, string, string) error { return nil }
func (s *stubWhitelistedBackend) EditCategory(context.Context, string, string) error   { return nil }
func (s *stubWhitelistedBackend) RemoveCategories(context.Context, []string) error     { return nil }
func (s *stubWhitelistedBackend) SetCategory(context.Context, []string, string) error  { return nil }
func (s *stubWhitelistedBackend) ListTags(context.Context) ([]string, error)           { return nil, nil }
func (s *stubWhitelistedBackend) CreateTags(context.Context, []string) error           { return nil }
func (s *stubWhitelistedBackend) DeleteTags(context.Context, []string) error           { return nil }
func (s *stubWhitelistedBackend) AddTags(context.Context, []string, []string) error    { return nil }
func (s *stubWhitelistedBackend) RemoveTags(context.Context, []string, []string) error { return nil }
func (s *stubWhitelistedBackend) GetTransferStats(ctx context.Context) (*core.TransferStats, error) {
	return s.Ping(ctx)
}
func (s *stubWhitelistedBackend) SetGlobalLimits(context.Context, core.GlobalLimitOptions) error {
	return nil
}
func (s *stubWhitelistedBackend) ToggleAltSpeed(context.Context) (bool, error) { return false, nil }
func (s *stubWhitelistedBackend) BanPeers(context.Context, []string) error     { return nil }
func (s *stubWhitelistedBackend) GetPreferences(context.Context) (map[string]any, error) {
	return nil, nil
}
func (s *stubWhitelistedBackend) SetPreferences(context.Context, map[string]any) error { return nil }
func (s *stubWhitelistedBackend) GetLogs(context.Context, int) ([]core.LogEntry, error) {
	return nil, nil
}

func TestSmartRoutingAndCrossSeedSafety(t *testing.T) {
	ctx := context.Background()
	cfg := config.Default()
	cfg.Profiles["pt-qb"] = config.ProfileConfig{Kind: core.BackendQBittorrent, URL: "http://127.0.0.1:8080"}
	cfg.Profiles["nas-tr"] = config.ProfileConfig{Kind: core.BackendTransmission, URL: "http://127.0.0.1:9091"}
	isBD := true
	cfg.RoutingRules = []config.RoutingRule{
		{Name: "bdmv-to-nas", IsBDMV: &isBD, TargetProfile: "nas-tr", AssignCategory: "bdmv"},
	}

	eng, err := engine.NewNativeEngine(engine.NativeConfig{
		ProfileName:    "native",
		StateDir:       t.TempDir(),
		DownloadDir:    t.TempDir(),
		DisableDHT:     true,
		DisableUTP:     true,
		NoDefaultPort:  true,
		EnforcePTGuard: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	defer eng.Close()

	qbStub := &stubWhitelistedBackend{
		name: "pt-qb",
		kind: core.BackendQBittorrent,
		torrents: []core.Torrent{
			{Profile: "pt-qb", Hash: "aaaa1111bbbb2222cccc3333dddd4444eeee5555", Name: "Ready.Release", Progress: 1.0, SavePath: "/data/pt", Private: true, Tags: []string{"hr"}, Ratio: 0.2},
			{Profile: "pt-qb", Hash: "ffff1111bbbb2222cccc3333dddd4444eeee5555", Name: "Downloading.Release", Progress: 0.45, SavePath: "/data/pt"},
		},
	}
	trStub := &stubWhitelistedBackend{name: "nas-tr", kind: core.BackendTransmission}

	mgr := NewManager(cfg)
	mgr.RegisterBackend("native", eng)
	mgr.RegisterBackend("pt-qb", qbStub)
	mgr.RegisterBackend("nas-tr", trStub)

	// Build a public file, a standard private torrent, and a private BDMV torrent.
	tmp := t.TempDir()
	f := filepath.Join(tmp, "linux.iso")
	_ = os.WriteFile(f, make([]byte, 32768), 0o644)

	pubBytes, _, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{InputPath: f, PieceLength: 16384})
	if err != nil {
		t.Fatal(err)
	}
	privBytes, _, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
		InputPath: f, PieceLength: 16384, Private: true, Trackers: []string{"https://pt.example.org/announce?passkey=0123456789abcdef0123456789abcdef"},
	})
	if err != nil {
		t.Fatal(err)
	}

	bdDir := filepath.Join(tmp, "Film.BDMV")
	_ = os.MkdirAll(filepath.Join(bdDir, "BDMV", "STREAM"), 0o755)
	_ = os.WriteFile(filepath.Join(bdDir, "BDMV", "index.bdmv"), []byte("INDX"), 0o644)
	_ = os.WriteFile(filepath.Join(bdDir, "BDMV", "STREAM", "00001.m2ts"), make([]byte, 32768), 0o644)
	bdBytes, _, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
		InputPath: bdDir, PieceLength: 16384, Private: true, Trackers: []string{"https://pt.example.org/announce"},
	})
	if err != nil {
		t.Fatal(err)
	}

	// 1. Public torrent -> native.
	resPub, err := mgr.AddTorrentSmart(ctx, "", core.AddOptions{TorrentBytes: pubBytes})
	if err != nil || resPub.Profile != "native" {
		t.Fatalf("expected public torrent on native, got %+v err=%v", resPub, err)
	}

	// 2. Private torrent -> auto-routed to PT-whitelisted pt-qb.
	resPriv, err := mgr.AddTorrentSmart(ctx, "", core.AddOptions{TorrentBytes: privBytes})
	if err != nil || resPriv.Profile != "pt-qb" || resPriv.RoutedBy != "auto-pt-whitelist" {
		t.Fatalf("expected private torrent auto-routed to pt-qb, got %+v err=%v", resPriv, err)
	}

	// 3. BDMV torrent -> matched explicit bdmv-to-nas rule.
	resBD, err := mgr.AddTorrentSmart(ctx, "", core.AddOptions{TorrentBytes: bdBytes})
	if err != nil || resBD.Profile != "nas-tr" || resBD.RoutedBy != "rule:bdmv-to-nas" {
		t.Fatalf("expected BDMV routed to nas-tr, got %+v err=%v", resBD, err)
	}

	// 4. Explicitly targeting native with private torrent -> blocked by PT guard.
	if _, err := mgr.AddTorrentSmart(ctx, "native", core.AddOptions{TorrentBytes: privBytes}); !core.IsCode(err, core.ErrCodePTBlocked) {
		t.Fatalf("expected ErrCodePTBlocked when forcing native for private torrent, got %v", err)
	}

	// 5. Cross-seed plan marks 100% ready and blocks 45% incomplete.
	plan, err := mgr.PlanCrossSeed(ctx, "pt-qb")
	if err != nil || len(plan) != 2 {
		t.Fatalf("PlanCrossSeed failed: %v %+v", err, plan)
	}
	if !plan[0].Ready || plan[1].Ready {
		t.Fatalf("unexpected cross-seed readiness: %+v", plan)
	}

	// 6. PreviewDelete flags protected H&R tag and low-ratio warning.
	prev, err := mgr.PreviewDelete(ctx, "pt-qb", []string{"aaaa1111bbbb2222cccc3333dddd4444eeee5555"}, true)
	if err != nil || len(prev.Protected) == 0 || len(prev.Warnings) == 0 {
		t.Fatalf("expected protected tag & H&R warning in delete preview: %+v err=%v", prev, err)
	}
}
