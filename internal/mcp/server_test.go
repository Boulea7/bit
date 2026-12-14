package mcp

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/engine"
	"github.com/Boulea7/bit/internal/router"
)

func TestMCPStdioAndStreamableHTTP(t *testing.T) {
	cfg := config.Default()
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

	mgr := router.NewManager(cfg)
	mgr.RegisterBackend("native", eng)
	srv := NewServer(mgr)

	// 1. Test stdio flow: initialize, tools/list, tools/call (bit_pt_whitelist), resources/list, prompts/list.
	inLines := strings.Join([]string{
		`{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}`,
		`{"jsonrpc":"2.0","method":"notifications/initialized"}`,
		`{"jsonrpc":"2.0","id":2,"method":"tools/list"}`,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"bit_pt_whitelist","arguments":{"query":"qbittorrent"}}}`,
		`{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"torrent://whitelist"}}`,
		`{"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"find-and-download","arguments":{"query":"Ubuntu 24.04"}}}`,
	}, "\n") + "\n"

	var out bytes.Buffer
	if err := srv.Protocol().ServeStdio(context.Background(), strings.NewReader(inLines), &out); err != nil {
		t.Fatalf("ServeStdio failed: %v", err)
	}
	lines := strings.Split(strings.TrimSpace(out.String()), "\n")
	if len(lines) != 5 {
		t.Fatalf("expected 5 responses (excluding notification), got %d: %s", len(lines), out.String())
	}

	var listResp JSONRPCResponse
	if err := json.Unmarshal([]byte(lines[1]), &listResp); err != nil {
		t.Fatal(err)
	}
	resMap := listResp.Result.(map[string]any)
	tools := resMap["tools"].([]any)
	if len(tools) != 17 {
		t.Fatalf("expected 17 registered MCP tools, got %d", len(tools))
	}

	// 2. Test Streamable HTTP endpoint (/mcp).
	ts := httptest.NewServer(srv.Protocol().HTTPHandler())
	defer ts.Close()

	reqBody := `{"jsonrpc":"2.0","id":10,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}`
	resp, err := http.Post(ts.URL+"/mcp", "application/json", strings.NewReader(reqBody))
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK || resp.Header.Get("Mcp-Session-Id") == "" {
		t.Fatalf("expected 200 with Mcp-Session-Id header, got %d sid=%q", resp.StatusCode, resp.Header.Get("Mcp-Session-Id"))
	}
}
