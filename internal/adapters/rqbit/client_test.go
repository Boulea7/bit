package rqbit

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestRqbitListAndStreamURL(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/torrents":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"torrents": []map[string]any{
					{"id": 3, "info_hash": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee", "name": "Debian.ISO", "output_folder": "/tmp/iso"},
				},
			})
		case "/torrents/3/stats/v1":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"state":          "live",
				"progress_bytes": 500,
				"total_bytes":    1000,
				"finished":       false,
			})
		case "/torrents/3/pause":
			w.WriteHeader(http.StatusOK)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer ts.Close()

	cl, err := New(Options{Profile: "rq", BaseURL: ts.URL})
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	items, err := cl.ListTorrents(ctx, core.ListFilter{})
	if err != nil || len(items) != 1 || items[0].Progress != 0.5 {
		t.Fatalf("ListTorrents failed: %v %+v", err, items)
	}
	u, err := cl.StreamURL(ctx, "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee", 0)
	if err != nil || u != ts.URL+"/torrents/3/stream/0" {
		t.Fatalf("unexpected StreamURL: %s err=%v", u, err)
	}
	if err := cl.StopTorrents(ctx, []string{items[0].Hash}); err != nil {
		t.Fatal(err)
	}
}
