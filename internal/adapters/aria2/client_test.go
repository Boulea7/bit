package aria2

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestAria2SecretTokenAndList(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req rpcReq
		_ = json.NewDecoder(r.Body).Decode(&req)
		if len(req.Params) == 0 || req.Params[0] != "token:mysecret" {
			_ = json.NewEncoder(w).Encode(map[string]any{"error": map[string]any{"code": 1, "message": "Unauthorized"}})
			return
		}
		switch req.Method {
		case "aria2.getGlobalStat":
			_ = json.NewEncoder(w).Encode(map[string]any{"result": map[string]any{
				"downloadSpeed": "1048576", "uploadSpeed": "2048", "numActive": "1", "numWaiting": "0", "numStopped": "0",
			}})
		case "aria2.getVersion":
			_ = json.NewEncoder(w).Encode(map[string]any{"result": map[string]any{"version": "1.37.0"}})
		case "aria2.tellActive":
			_ = json.NewEncoder(w).Encode(map[string]any{"result": []map[string]any{
				{
					"gid": "2089b05ecca3d829", "status": "active", "totalLength": "1000", "completedLength": "250",
					"infoHash":   "ffffffffffffffffffffffffffffffffffffffff",
					"bittorrent": map[string]any{"info": map[string]any{"name": "ArchLinux.iso"}},
				},
			}})
		default:
			_ = json.NewEncoder(w).Encode(map[string]any{"result": []any{}})
		}
	}))
	defer ts.Close()

	cl, err := New(Options{Profile: "a2", BaseURL: ts.URL, Secret: "mysecret"})
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	stats, err := cl.Ping(ctx)
	if err != nil || stats.DownloadSpeed != 1048576 {
		t.Fatalf("Ping failed: %v %+v", err, stats)
	}
	items, err := cl.ListTorrents(ctx, core.ListFilter{})
	if err != nil || len(items) != 1 || items[0].Name != "ArchLinux.iso" {
		t.Fatalf("ListTorrents failed: %v %+v", err, items)
	}
}
