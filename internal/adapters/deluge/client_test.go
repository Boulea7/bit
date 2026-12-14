package deluge

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestDelugeRPCAuthAndList(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req rpcReq
		_ = json.NewDecoder(r.Body).Decode(&req)
		switch req.Method {
		case "auth.login":
			_ = json.NewEncoder(w).Encode(map[string]any{"id": req.ID, "result": true, "error": nil})
		case "core.get_torrents_status":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"id": req.ID,
				"result": map[string]any{
					"cccccccccccccccccccccccccccccccccccccccc": map[string]any{
						"hash":       "cccccccccccccccccccccccccccccccccccccccc",
						"name":       "Race.2026.1080p.BluRay",
						"state":      "Downloading",
						"progress":   55.5,
						"total_size": 12000000000,
						"label":      "racing",
						"private":    true,
					},
				},
			})
		case "core.pause_torrent", "core.resume_torrent":
			_ = json.NewEncoder(w).Encode(map[string]any{"id": req.ID, "result": true})
		default:
			_ = json.NewEncoder(w).Encode(map[string]any{"id": req.ID, "result": map[string]any{}})
		}
	}))
	defer ts.Close()

	cl, err := New(Options{Profile: "seedbox-deluge", BaseURL: ts.URL, Password: "pw"})
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	items, err := cl.ListTorrents(ctx, core.ListFilter{Category: "racing"})
	if err != nil || len(items) != 1 || items[0].State != core.StateDownloading {
		t.Fatalf("ListTorrents failed: %v %+v", err, items)
	}
	if err := cl.StopTorrents(ctx, []string{items[0].Hash}); err != nil {
		t.Fatal(err)
	}
}
