package cli

import (
	"fmt"
	"io"
	"os"
	"strings"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/router"
	"github.com/spf13/cobra"
)

// Build metadata injected via ldflags.
var (
	Version   = "0.1.0-dev"
	Commit    = "local"
	BuildDate = "unknown"
)

// GlobalFlags controls output format, profile selection, and config loading across all commands.
type GlobalFlags struct {
	ConfigPath string
	Profile    string
	JSON       bool
	JSONL      bool
	Fields     string
	Compact    bool
	Quiet      bool
}

// App bundles CLI dependencies so commands can be tested cleanly without global state.
type App struct {
	In       io.Reader
	Out      io.Writer
	ErrOut   io.Writer
	Flags    GlobalFlags
	injected *router.Manager
	mgr      *router.Manager
	cfg      *config.Config
}

// NewApp creates a default CLI runtime targeting stdio.
func NewApp() *App {
	return &App{
		In:     os.Stdin,
		Out:    os.Stdout,
		ErrOut: os.Stderr,
	}
}

// NewTestApp creates a CLI runtime backed by an injected router.Manager.
func NewTestApp(mgr *router.Manager, out, errOut io.Writer) *App {
	return &App{
		In:       strings.NewReader(""),
		Out:      out,
		ErrOut:   errOut,
		injected: mgr,
		cfg:      mgr.Config(),
	}
}

func (a *App) manager() (*router.Manager, error) {
	if a.injected != nil {
		return a.injected, nil
	}
	if a.mgr != nil {
		return a.mgr, nil
	}
	cfg, err := config.Load(a.Flags.ConfigPath)
	if err != nil {
		return nil, err
	}
	a.cfg = cfg
	a.mgr = router.NewManager(cfg)
	return a.mgr, nil
}

func (a *App) backend() (core.Backend, error) {
	mgr, err := a.manager()
	if err != nil {
		return nil, err
	}
	return mgr.Backend(a.Flags.Profile)
}

// RootCommand constructs the complete Cobra command tree for `bit`.
func (a *App) RootCommand() *cobra.Command {
	root := &cobra.Command{
		Use:           "bit",
		Short:         "Agent-native BitTorrent client, multi-backend control plane, and MCP server",
		SilenceUsage:  true,
		SilenceErrors: true,
	}

	root.SetIn(a.In)
	root.SetOut(a.Out)
	root.SetErr(a.ErrOut)

	pf := root.PersistentFlags()
	pf.StringVar(&a.Flags.ConfigPath, "config", "", "Path to YAML config file (default $BIT_CONFIG or ~/.config/bit/config.yaml)")
	pf.StringVarP(&a.Flags.Profile, "profile", "p", "", "Target backend profile (or 'all' for list/status)")
	pf.BoolVar(&a.Flags.JSON, "json", false, "Emit structured JSON output")
	pf.BoolVar(&a.Flags.JSONL, "jsonl", false, "Emit newline-delimited JSON output")
	pf.StringVar(&a.Flags.Fields, "fields", "", "Comma-separated JSON fields to keep (token-saving projection)")
	pf.BoolVar(&a.Flags.Compact, "compact", false, "Emit compact torrent summaries")
	pf.BoolVarP(&a.Flags.Quiet, "quiet", "q", false, "Emit minimal identifiers (hashes/IDs) only")

	a.addTorrentCommands(root)
	a.addOrganizeCommands(root)
	a.addTransferCommands(root)
	a.addDiscoverCommands(root)
	a.addMetaCommands(root)
	a.addSystemCommands(root)
	return root
}

// Execute runs the CLI and prints structured errors on failure.
func Execute() int {
	app := NewApp()
	cmd := app.RootCommand()
	if err := cmd.Execute(); err != nil {
		if app.Flags.JSON || app.Flags.JSONL {
			_ = app.emitStructuredError(err)
		} else {
			fmt.Fprintf(app.ErrOut, "error: %s\n", core.RedactString(err.Error()))
		}
		return exitCodeForError(err)
	}
	return 0
}

func exitCodeForError(err error) int {
	switch {
	case core.IsCode(err, core.ErrCodeNotFound):
		return 3
	case core.IsCode(err, core.ErrCodePTBlocked):
		return 4
	case core.IsCode(err, core.ErrCodeConfirmationRequired):
		return 5
	case core.IsCode(err, core.ErrCodeAuthFailed):
		return 6
	case core.IsCode(err, core.ErrCodeDaemonUnreachable):
		return 7
	default:
		return 1
	}
}
