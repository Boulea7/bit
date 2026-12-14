package engine

import (
	"bytes"
	"context"
	"crypto/rand"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/torrentmeta"
)

func TestNativeEngineLiveLoopbackTransferAndPTGuard(t *testing.T) {
	ctx := context.Background()

	// Prepare payload to seed via loopback P2P transfer.
	seedDataDir := t.TempDir()
	payload := make([]byte, 128*1024)
	if _, err := rand.Read(payload); err != nil {
		t.Fatal(err)
	}
	payloadFile := filepath.Join(seedDataDir, "sample.bin")
	if err := os.WriteFile(payloadFile, payload, 0o644); err != nil {
		t.Fatal(err)
	}

	// Build public torrent for live loopback P2P transfer.
	pubTorrentBytes, meta, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
		InputPath:   payloadFile,
		PieceLength: 16384,
		Private:     false,
	})
	if err != nil {
		t.Fatalf("CreateTorrent failed: %v", err)
	}

	seeder, err := NewNativeEngine(NativeConfig{
		ProfileName:    "seeder",
		StateDir:       t.TempDir(),
		DownloadDir:    seedDataDir,
		DisableDHT:     true,
		DisableUTP:     true,
		NoDefaultPort:  true,
		EnforcePTGuard: true,
	})
	if err != nil {
		t.Fatalf("start seeder: %v", err)
	}
	defer seeder.Close()

	leecherDir := t.TempDir()
	leecher, err := NewNativeEngine(NativeConfig{
		ProfileName:    "leecher",
		StateDir:       t.TempDir(),
		DownloadDir:    leecherDir,
		DisableDHT:     true,
		DisableUTP:     true,
		NoDefaultPort:  true,
		EnforcePTGuard: true,
	})
	if err != nil {
		t.Fatalf("start leecher: %v", err)
	}
	defer leecher.Close()

	// Verify BEP 27 PT guard blocks private torrent on native engine by default.
	privBytes, _, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
		InputPath:   payloadFile,
		PieceLength: 16384,
		Private:     true,
		Trackers:    []string{"https://pt.example.org/announce?passkey=0123456789abcdef0123456789abcdef"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := leecher.AddTorrent(ctx, core.AddOptions{TorrentBytes: privBytes}); !core.IsCode(err, core.ErrCodePTBlocked) {
		t.Fatalf("expected PT guard block on private torrent, got %v", err)
	}

	// Add public torrent to both seeder and leecher, connect directly over loopback.
	if _, err := seeder.AddTorrent(ctx, core.AddOptions{
		TorrentBytes: pubTorrentBytes,
		SavePath:     seedDataDir,
		Category:     "iso",
		Tags:         []string{"public", "test"},
	}); err != nil {
		t.Fatalf("seeder add failed: %v", err)
	}
	if err := seeder.RecheckTorrents(ctx, []string{meta.InfoHashV1}); err != nil {
		t.Fatalf("seeder recheck failed: %v", err)
	}

	if _, err := leecher.AddTorrent(ctx, core.AddOptions{
		TorrentBytes:       pubTorrentBytes,
		SavePath:           leecherDir,
		Sequential:         true,
		FirstLastPiecePrio: true,
	}); err != nil {
		t.Fatalf("leecher add failed: %v", err)
	}

	lt, ok := leecher.RawTorrent(meta.InfoHashV1)
	if !ok {
		t.Fatalf("leecher missing raw torrent")
	}
	lt.AddClientPeer(seeder.RawClient())

	deadline := time.Now().Add(15 * time.Second)
	for time.Now().Before(deadline) {
		got, err := leecher.GetTorrent(ctx, meta.InfoHashV1)
		if err == nil && got.Progress >= 1.0 {
			break
		}
		time.Sleep(100 * time.Millisecond)
	}

	got, err := leecher.GetTorrent(ctx, meta.InfoHashV1)
	if err != nil {
		t.Fatalf("GetTorrent failed: %v", err)
	}
	if got.Progress < 1.0 {
		t.Fatalf("expected 100%% loopback transfer, got progress=%.2f", got.Progress)
	}

	downloaded, err := os.ReadFile(filepath.Join(leecherDir, "sample.bin"))
	if err != nil {
		t.Fatalf("read downloaded payload: %v", err)
	}
	if !bytes.Equal(downloaded, payload) {
		t.Fatalf("downloaded bytes do not match seeded payload")
	}

	// Verify file listing, tags, categories, and alt-speed toggle.
	files, err := leecher.GetFiles(ctx, meta.InfoHashV1)
	if err != nil || len(files) != 1 || files[0].Progress < 1.0 {
		t.Fatalf("unexpected files: %+v err=%v", files, err)
	}
	if err := leecher.AddTags(ctx, []string{meta.InfoHashV1}, []string{"verified"}); err != nil {
		t.Fatal(err)
	}
	alt, err := leecher.ToggleAltSpeed(ctx)
	if err != nil || !alt {
		t.Fatalf("expected alt speed enabled, got %v err=%v", alt, err)
	}
}
