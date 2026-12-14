package qbittorrent

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestQBittorrentV5AndV4StopStartCompatibility(t *testing.T) {
	runCase := func(t *testing.T, webAPIVer, wantStopPath, wantStartPath string) {
		t.Helper()
		var called []string
		ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			called = append(called, r.URL.Path)
			switch r.URL.Path {
			case "/api/v2/auth/login":
				http.SetCookie(w, &http.Cookie{Name: "SID", Value: "test-sid"})
				_, _ = w.Write([]byte("Ok."))
			case "/api/v2/app/version":
				_, _ = w.Write([]byte("v5.0.3"))
			case "/api/v2/app/webApiVersion":
				_, _ = w.Write([]byte(webAPIVer))
			case "/api/v2/torrents/info":
				_ = json.NewEncoder(w).Encode([]map[string]any{
					{
						"hash":     "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
						"name":     "Dune.2024.2160p.REMUX",
						"state":    "uploading",
						"progress": 1.0,
						"size":     50000000000,
						"tracker":  "https://pt.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef",
						"tags":     "pt, hr",
						"private":  true,
						"seq_dl":   false,
					},
				})
			case "/api/v2/torrents/trackers":
				_ = json.NewEncoder(w).Encode([]map[string]any{
					{
						"url":    "https://pt.example.org/announce.php?passkey=0123456789abcdef0123456789abcdef",
						"status": 2,
						"tier":   0,
					},
				})
			case "/api/v2/transfer/info":
				_ = json.NewEncoder(w).Encode(map[string]any{
					"dl_info_speed":     1024,
					"up_info_speed":     2048,
					"connection_status": "connected",
				})
			case "/api/v2/transfer/speedLimitsMode":
				_, _ = w.Write([]byte("0"))
			case "/api/v2/torrents/stop", "/api/v2/torrents/start",
				"/api/v2/torrents/pause", "/api/v2/torrents/resume",
				"/api/v2/torrents/toggleSequentialDownload",
				"/api/v2/torrents/addTags":
				w.WriteHeader(http.StatusOK)
			default:
				w.WriteHeader(http.StatusNotFound)
			}
		}))
		defer ts.Close()

		cl, err := New(Options{Profile: "qb", BaseURL: ts.URL, Username: "admin", Password: "secret"})
		if err != nil {
			t.Fatal(err)
		}
		ctx := context.Background()

		items, err := cl.ListTorrents(ctx, core.ListFilter{})
		if err != nil || len(items) != 1 {
			t.Fatalf("ListTorrents failed: %v %+v", err, items)
		}
		// Ensure passkey redaction is enforced on tracker URLs.
		if strings.Contains(items[0].Tracker, "0123456789abcdef") {
			t.Fatalf("tracker passkey leaked: %s", items[0].Tracker)
		}
		trackers, err := cl.GetTrackers(ctx, items[0].Hash)
		if err != nil || len(trackers) != 1 || strings.Contains(trackers[0].URL, "0123456789abcdef") {
			t.Fatalf("GetTrackers failed or leaked passkey: %+v err=%v", trackers, err)
		}

		if err := cl.StopTorrents(ctx, []string{items[0].Hash}); err != nil {
			t.Fatalf("StopTorrents failed: %v", err)
		}
		if err := cl.StartTorrents(ctx, []string{items[0].Hash}); err != nil {
			t.Fatalf("StartTorrents failed: %v", err)
		}

		foundStop, foundStart := false, false
		for _, p := range called {
			if p == wantStopPath {
				foundStop = true
			}
			if p == wantStartPath {
				foundStart = true
			}
		}
		if !foundStop || !foundStart {
			t.Fatalf("expected endpoints %s and %s, got calls %v", wantStopPath, wantStartPath, called)
		}

		// Verify idempotent sequential toggle.
		seq := true
		if err := cl.SetTorrentFlags(ctx, []string{items[0].Hash}, core.FlagOptions{Sequential: &seq}); err != nil {
			t.Fatalf("SetTorrentFlags failed: %v", err)
		}
	}

	t.Run("v5_api", func(t *testing.T) {
		runCase(t, "2.11.2", "/api/v2/torrents/stop", "/api/v2/torrents/start")
	})
	t.Run("v4_api", func(t *testing.T) {
		runCase(t, "2.9.3", "/api/v2/torrents/pause", "/api/v2/torrents/resume")
	})
}
