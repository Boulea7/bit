package transmission

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestTransmission409HandshakeAndOperations(t *testing.T) {
	const expectedSID = "tr-session-abc"
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("X-Transmission-Session-Id") != expectedSID {
			w.Header().Set("X-Transmission-Session-Id", expectedSID)
			w.WriteHeader(http.StatusConflict)
			return
		}
		var req rpcRequest
		_ = json.NewDecoder(r.Body).Decode(&req)
		switch req.Method {
		case "session-stats":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"result": "success",
				"arguments": map[string]any{
					"activeTorrentCount": 1,
					"torrentCount":       1,
					"downloadSpeed":      5000,
					"uploadSpeed":        9000,
				},
			})
		case "session-get":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"result":    "success",
				"arguments": map[string]any{"version": "4.0.6", "alt-speed-enabled": false},
			})
		case "torrent-get":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"result": "success",
				"arguments": map[string]any{
					"torrents": []map[string]any{
						{
							"hashString":  "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
							"name":        "Ubuntu.BDMV",
							"status":      6,
							"percentDone": 1.0,
							"totalSize":   42000000000,
							"isPrivate":   true,
							"labels":      []string{"nas", "bd"},
							"trackers":    []map[string]any{{"announce": "https://pt.example.org/0123456789abcdef0123456789abcdef/announce", "tier": 0}},
						},
					},
				},
			})
		case "torrent-start", "torrent-stop", "session-set":
			_ = json.NewEncoder(w).Encode(map[string]any{"result": "success", "arguments": map[string]any{}})
		default:
			_ = json.NewEncoder(w).Encode(map[string]any{"result": "unknown method"})
		}
	}))
	defer ts.Close()

	cl, err := New(Options{Profile: "nas-tr", BaseURL: ts.URL})
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()

	stats, err := cl.Ping(ctx)
	if err != nil || stats.UploadSpeed != 9000 {
		t.Fatalf("Ping failed: %v %+v", err, stats)
	}
	items, err := cl.ListTorrents(ctx, core.ListFilter{Tag: "bd"})
	if err != nil || len(items) != 1 || items[0].State != core.StateSeeding {
		t.Fatalf("ListTorrents failed: %v %+v", err, items)
	}
	if strings.Contains(items[0].Tracker, "0123456789abcdef") {
		t.Fatalf("passkey leaked in Transmission tracker: %s", items[0].Tracker)
	}
	if err := cl.StopTorrents(ctx, []string{items[0].Hash}); err != nil {
		t.Fatal(err)
	}
}
