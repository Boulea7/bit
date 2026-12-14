package config

import (
	"os"
	"path/filepath"
	"testing"

	"github.com/Boulea7/bit/internal/core"
)

func TestLoadWithEnvExpansionAndWhitelistedOrder(t *testing.T) {
	t.Setenv("TEST_QB_PASS", "hunter2")
	t.Setenv("TEST_PROWLARR_KEY", "abc999")

	dir := t.TempDir()
	cfgPath := filepath.Join(dir, "config.yaml")
	raw := `
default_profile: native
profiles:
  native:
    kind: native
    save_path: ~/Downloads/public
  nas-tr:
    kind: transmission
    url: http://127.0.0.1:9091/transmission/rpc
  pt-qb:
    kind: qbittorrent
    url: http://127.0.0.1:8080
    username: admin
    password: ${TEST_QB_PASS}
indexers:
  - name: prowlarr
    type: torznab
    url: http://127.0.0.1:9696/1/api
    api_key: ${TEST_PROWLARR_KEY}
    enabled: true
`
	if err := os.WriteFile(cfgPath, []byte(raw), 0o600); err != nil {
		t.Fatal(err)
	}

	cfg, err := Load(cfgPath)
	if err != nil {
		t.Fatalf("Load failed: %v", err)
	}
	if cfg.Profiles["pt-qb"].Password != "hunter2" {
		t.Fatalf("env var did not expand for password")
	}
	if cfg.Indexers[0].APIKey != "abc999" {
		t.Fatalf("env var did not expand for indexer api_key")
	}
	if cfg.Profiles["native"].IsPTWhitelisted() {
		t.Fatalf("native profile must not be PT whitelisted by default")
	}
	if !cfg.Profiles["pt-qb"].IsPTWhitelisted() || !cfg.Profiles["nas-tr"].IsPTWhitelisted() {
		t.Fatalf("qBittorrent and Transmission should be PT whitelisted by default")
	}
	wl := cfg.WhitelistedProfileNames()
	if len(wl) != 2 || wl[0] != "pt-qb" || wl[1] != "nas-tr" {
		t.Fatalf("expected [pt-qb nas-tr], got %v", wl)
	}
	if cfg.Profiles["pt-qb"].Kind != core.BackendQBittorrent {
		t.Fatalf("unexpected kind: %s", cfg.Profiles["pt-qb"].Kind)
	}
}
