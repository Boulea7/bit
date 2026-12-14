package ptguard

import (
	"testing"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
)

func TestEvaluateAddBlocksPrivateOnNativeAndAllowsOnQB(t *testing.T) {
	cfg := config.Default()
	cfg.Profiles["pt-qb"] = config.ProfileConfig{
		Kind: core.BackendQBittorrent,
		URL:  "http://127.0.0.1:8080",
	}

	privateMeta := &core.TorrentMeta{
		Name:    "Private.Release.BDMV",
		Private: true,
		IsBDMV:  true,
	}

	dec, err := EvaluateAdd(cfg, "native", privateMeta, false)
	if err == nil || !core.IsCode(err, core.ErrCodePTBlocked) {
		t.Fatalf("expected ErrCodePTBlocked on native, got dec=%+v err=%v", dec, err)
	}
	if len(dec.SuggestedProfiles) != 1 || dec.SuggestedProfiles[0] != "pt-qb" {
		t.Fatalf("expected suggested profile pt-qb, got %v", dec.SuggestedProfiles)
	}

	// Explicit override allowed for self-hosted private swarm.
	decOverride, err := EvaluateAdd(cfg, "native", privateMeta, true)
	if err != nil || !decOverride.Allowed || len(decOverride.Warnings) == 0 {
		t.Fatalf("expected override allowed with warning, got dec=%+v err=%v", decOverride, err)
	}

	// Whitelisted qBittorrent allowed with BDMV guidance warning.
	decQB, err := EvaluateAdd(cfg, "pt-qb", privateMeta, false)
	if err != nil || !decQB.Allowed || len(decQB.Warnings) == 0 {
		t.Fatalf("expected pt-qb allowed with BDMV note, got dec=%+v err=%v", decQB, err)
	}

	// Public torrent allowed on native.
	pubMeta := &core.TorrentMeta{Name: "debian.iso", Private: false}
	decPub, err := EvaluateAdd(cfg, "native", pubMeta, false)
	if err != nil || !decPub.Allowed {
		t.Fatalf("expected public torrent allowed on native, got err=%v", err)
	}
}
