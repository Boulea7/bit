package cli

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/engine"
	"github.com/Boulea7/bit/internal/router"
)

func TestCLIEndToEndMetaAddListRemoveGuard(t *testing.T) {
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

	run := func(args ...string) (string, error) {
		var out, errBuf bytes.Buffer
		app := NewTestApp(mgr, &out, &errBuf)
		cmd := app.RootCommand()
		cmd.SetArgs(args)
		err := cmd.Execute()
		return out.String(), err
	}

	// 1. Create a public .torrent via `bit meta create`.
	tmp := t.TempDir()
	sample := filepath.Join(tmp, "dataset.bin")
	if err := os.WriteFile(sample, make([]byte, 32768), 0o644); err != nil {
		t.Fatal(err)
	}
	torPath := filepath.Join(tmp, "dataset.torrent")
	out, err := run("--json", "meta", "create", sample, "-o", torPath, "--piece-size", "16384")
	if err != nil {
		t.Fatalf("meta create failed: %v\n%s", err, out)
	}

	// 2. Add via `bit add` with protected tag "hr".
	addOut, err := run("--json", "add", torPath, "--tags", "hr,public")
	if err != nil {
		t.Fatalf("add failed: %v\n%s", err, addOut)
	}
	var addRes core.AddResult
	if err := json.Unmarshal([]byte(addOut), &addRes); err != nil || addRes.Hash == "" {
		t.Fatalf("invalid add JSON: %s", addOut)
	}

	// 3. List with --json --compact --fields projection.
	listOut, err := run("--json", "--compact", "--fields", "hash,name", "list")
	if err != nil {
		t.Fatalf("list failed: %v", err)
	}
	if !strings.Contains(listOut, addRes.Hash) || strings.Contains(listOut, "dl_speed") {
		t.Fatalf("unexpected projected list output: %s", listOut)
	}

	// 4. Attempting to remove protected-tag torrent without --confirm is blocked.
	if _, err := run("remove", addRes.Hash); !core.IsCode(err, core.ErrCodeConfirmationRequired) {
		t.Fatalf("expected confirmation required for protected tag, got %v", err)
	}

	// 5. Removing with --confirm succeeds.
	if _, err := run("--json", "remove", addRes.Hash, "--confirm"); err != nil {
		t.Fatalf("confirmed remove failed: %v", err)
	}

	// 6. Query PT whitelist database.
	wlOut, err := run("--json", "whitelist", "banned")
	if err != nil || !strings.Contains(wlOut, "BitComet") {
		t.Fatalf("whitelist failed: %v %s", err, wlOut)
	}
}
