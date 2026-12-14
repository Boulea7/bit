package daemon

import (
	"context"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/engine"
	"github.com/Boulea7/bit/internal/torrentmeta"
)

func TestDaemonHTTPControlAndRangeStreaming(t *testing.T) {
	ctx := context.Background()
	dataDir := t.TempDir()
	sampleData := []byte("hello-bit-range-streaming-payload-0123456789")
	samplePath := filepath.Join(dataDir, "clip.txt")
	if err := os.WriteFile(samplePath, sampleData, 0o644); err != nil {
		t.Fatal(err)
	}

	rawTorrent, meta, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
		InputPath:   samplePath,
		PieceLength: 16384,
	})
	if err != nil {
		t.Fatal(err)
	}

	eng, err := engine.NewNativeEngine(engine.NativeConfig{
		ProfileName:    "native",
		StateDir:       t.TempDir(),
		DownloadDir:    dataDir,
		DisableDHT:     true,
		DisableUTP:     true,
		NoDefaultPort:  true,
		EnforcePTGuard: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	defer eng.Close()

	srv := NewServer(eng, "secret-token")
	ts := httptest.NewServer(srv.Handler())
	defer ts.Close()

	cl := NewClient("native", ts.URL, "secret-token", 10*time.Second)

	// Verify auth rejection with wrong token.
	badCl := NewClient("native", ts.URL, "wrong", 5*time.Second)
	if _, err := badCl.Ping(ctx); !core.IsCode(err, core.ErrCodeAuthFailed) {
		t.Fatalf("expected auth failed, got %v", err)
	}

	if _, err := cl.AddTorrent(ctx, core.AddOptions{
		TorrentBytes: rawTorrent,
		SavePath:     dataDir,
		Category:     "media",
		Tags:         []string{"demo"},
	}); err != nil {
		t.Fatalf("AddTorrent failed: %v", err)
	}
	if err := cl.RecheckTorrents(ctx, []string{meta.InfoHashV1}); err != nil {
		t.Fatalf("Recheck failed: %v", err)
	}

	list, err := cl.ListTorrents(ctx, core.ListFilter{Tag: "demo"})
	if err != nil || len(list) != 1 {
		t.Fatalf("expected 1 torrent, got %+v err=%v", list, err)
	}

	// Verify HTTP Range streaming endpoint serves exact byte range.
	streamURL, err := cl.StreamURL(ctx, meta.InfoHashV1, 0)
	if err != nil {
		t.Fatal(err)
	}
	req, _ := http.NewRequestWithContext(ctx, http.MethodGet, streamURL, nil)
	req.Header.Set("Authorization", "Bearer secret-token")
	req.Header.Set("Range", "bytes=6-14")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != http.StatusPartialContent || string(body) != "bit-range" {
		t.Fatalf("expected 206 'bit-range', got %d %q", resp.StatusCode, string(body))
	}
}
