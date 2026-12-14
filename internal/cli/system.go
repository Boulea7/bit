package cli

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"os/signal"
	"strings"
	"syscall"
	"time"

	"github.com/Boulea7/bit/internal/config"
	"github.com/Boulea7/bit/internal/daemon"
	"github.com/Boulea7/bit/internal/engine"
	"github.com/Boulea7/bit/internal/mcp"
	"github.com/Boulea7/bit/internal/ptguard"
	"github.com/Boulea7/bit/internal/router"
	"github.com/spf13/cobra"
)

func (a *App) addSystemCommands(root *cobra.Command) {
	// daemon
	var (
		listenAddr, socketPath, stateDir, downloadDir, authToken string
		torrentPort                                              int
		withMCP                                                  bool
		mcpAddr                                                  string
	)
	daemonCmd := &cobra.Command{
		Use:   "daemon",
		Short: "Run the built-in BitTorrent engine, local HTTP/Unix API, and HTTP Range streamer",
		RunE: func(cmd *cobra.Command, args []string) error {
			cfg, err := config.Load(a.Flags.ConfigPath)
			if err != nil {
				return err
			}
			if listenAddr == "" {
				listenAddr = cfg.Daemon.ListenAddr
			}
			if socketPath == "" {
				socketPath = cfg.Daemon.SocketPath
			}
			if stateDir == "" {
				stateDir = cfg.Daemon.StateDir
			}
			if downloadDir == "" {
				downloadDir = cfg.Daemon.DownloadDir
			}
			if torrentPort == 0 {
				torrentPort = cfg.Daemon.TorrentPort
			}
			if authToken == "" {
				authToken = cfg.Daemon.AuthToken
			}

			eng, err := engine.NewNativeEngine(engine.NativeConfig{
				ProfileName:    "native",
				StateDir:       stateDir,
				DownloadDir:    downloadDir,
				ListenPort:     torrentPort,
				EnforcePTGuard: cfg.Safety.EnforcePTGuard,
				StreamBaseURL:  "http://" + listenAddr,
			})
			if err != nil {
				return err
			}
			defer eng.Close()

			ctx, stop := signal.NotifyContext(cmd.Context(), os.Interrupt, syscall.SIGTERM)
			defer stop()

			if withMCP {
				mgr := router.NewManager(cfg)
				mgr.RegisterBackend("native", eng)
				mcpSrv := mcp.NewServer(mgr)
				httpSrv := &http.Server{
					Addr:              mcpAddr,
					Handler:           mcpSrv.Protocol().HTTPHandler(),
					ReadHeaderTimeout: 10 * time.Second,
				}
				go func() {
					fmt.Fprintf(a.ErrOut, "bit MCP Streamable HTTP listening on http://%s/mcp\n", mcpAddr)
					_ = httpSrv.ListenAndServe()
				}()
				go func() {
					<-ctx.Done()
					shutCtx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
					defer cancel()
					_ = httpSrv.Shutdown(shutCtx)
				}()
			}

			srv := daemon.NewServer(eng, authToken)
			fmt.Fprintf(a.ErrOut, "bit daemon listening on http://%s (downloads: %s, PT guard: %v)\n",
				listenAddr, downloadDir, cfg.Safety.EnforcePTGuard)
			return srv.ListenAndServe(ctx, listenAddr, socketPath)
		},
	}
	daemonCmd.Flags().StringVar(&listenAddr, "listen", "", "HTTP listen address (default 127.0.0.1:19090)")
	daemonCmd.Flags().StringVar(&socketPath, "socket", "", "Optional Unix domain socket path")
	daemonCmd.Flags().StringVar(&stateDir, "state-dir", "", "Persistent engine state directory")
	daemonCmd.Flags().StringVar(&downloadDir, "download-dir", "", "Default download directory")
	daemonCmd.Flags().IntVar(&torrentPort, "torrent-port", 0, "BitTorrent P2P listen port")
	daemonCmd.Flags().StringVar(&authToken, "token", "", "Optional Bearer auth token for local API")
	daemonCmd.Flags().BoolVar(&withMCP, "with-mcp", false, "Also serve MCP Streamable HTTP endpoint")
	daemonCmd.Flags().StringVar(&mcpAddr, "mcp-addr", "127.0.0.1:19091", "MCP Streamable HTTP listen address when --with-mcp is set")
	root.AddCommand(daemonCmd)

	// mcp
	var transport, httpAddr string
	mcpCmd := &cobra.Command{
		Use:   "mcp",
		Short: "Start the Model Context Protocol (MCP) server for AI agents (stdio or Streamable HTTP)",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			srv := mcp.NewServer(mgr)
			ctx, stop := signal.NotifyContext(cmd.Context(), os.Interrupt, syscall.SIGTERM)
			defer stop()

			switch strings.ToLower(transport) {
			case "stdio":
				return srv.Protocol().ServeStdio(ctx, a.In, a.Out)
			case "http":
				httpSrv := &http.Server{
					Addr:              httpAddr,
					Handler:           srv.Protocol().HTTPHandler(),
					ReadHeaderTimeout: 10 * time.Second,
				}
				go func() {
					<-ctx.Done()
					shutCtx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
					defer cancel()
					_ = httpSrv.Shutdown(shutCtx)
				}()
				fmt.Fprintf(a.ErrOut, "bit MCP Streamable HTTP listening on http://%s/mcp\n", httpAddr)
				if err := httpSrv.ListenAndServe(); err != nil && err != http.ErrServerClosed {
					return err
				}
				return nil
			default:
				return fmt.Errorf("unsupported MCP transport %q (expected stdio or http)", transport)
			}
		},
	}
	mcpCmd.Flags().StringVar(&transport, "transport", "stdio", "MCP transport: stdio or http")
	mcpCmd.Flags().StringVar(&httpAddr, "addr", "127.0.0.1:19091", "Listen address for --transport http")
	root.AddCommand(mcpCmd)

	// profiles & doctor
	root.AddCommand(&cobra.Command{
		Use:   "profiles",
		Short: "List configured backend profiles and routing rules",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			cfg := mgr.Config()
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{
					"default_profile": cfg.DefaultProfile,
					"profiles":        cfg.Profiles,
					"routing_rules":   cfg.RoutingRules,
				})
			}
			rows := make([][]string, 0, len(cfg.Profiles))
			for _, name := range mgr.ProfileNames() {
				p := cfg.Profiles[name]
				def := ""
				if name == cfg.DefaultProfile {
					def = "*"
				}
				wl := "no"
				if p.IsPTWhitelisted() {
					wl = "yes"
				}
				rows = append(rows, []string{def, name, string(p.Kind), wl, p.URL, p.Description})
			}
			a.printTable([]string{"DEF", "PROFILE", "KIND", "PT_SAFE", "URL", "DESCRIPTION"}, rows)
			return nil
		},
	})

	root.AddCommand(&cobra.Command{
		Use:   "doctor",
		Short: "Check connectivity, versions, and PT readiness of every configured backend",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			health := mgr.Doctor(cmd.Context())
			if a.wantsStructured() {
				return a.emitStructured(health)
			}
			rows := make([][]string, 0, len(health))
			for _, h := range health {
				status := "OK"
				detail := h.Version
				if !h.Reachable {
					status = "FAIL"
					detail = h.Error
				}
				rows = append(rows, []string{h.Name, string(h.Kind), fmt.Sprintf("%v", h.PTWhitelisted), status, truncate(detail, 60)})
			}
			a.printTable([]string{"PROFILE", "KIND", "PT_SAFE", "CHECK", "DETAIL"}, rows)
			return nil
		},
	})

	// whitelist
	root.AddCommand(&cobra.Command{
		Use:   "whitelist [query]",
		Short: "Inspect the built-in PT/BD client compliance reference database",
		Args:  cobra.MaximumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			q := ""
			if len(args) == 1 {
				q = args[0]
			}
			entries := ptguard.LookupClient(q)
			if a.wantsStructured() {
				return a.emitStructured(entries)
			}
			rows := make([][]string, 0, len(entries))
			for _, e := range entries {
				rows = append(rows, []string{strings.ToUpper(e.Tier), e.Client, e.PeerIDPrefix, truncate(e.RecommendedFor, 48)})
			}
			a.printTable([]string{"TIER", "CLIENT", "PEER_ID", "RECOMMENDED_FOR"}, rows)
			return nil
		},
	})

	// config init
	cfgCmd := &cobra.Command{
		Use:   "config",
		Short: "Inspect or initialize bit configuration",
	}
	var forceInit bool
	initCmd := &cobra.Command{
		Use:   "init",
		Short: "Write a starter YAML configuration file",
		RunE: func(cmd *cobra.Command, args []string) error {
			target := a.Flags.ConfigPath
			if target == "" {
				target = config.DefaultConfigPath()
			}
			if !forceInit {
				if _, err := os.Stat(target); err == nil {
					return fmt.Errorf("config file %s already exists (use --force to overwrite)", target)
				}
			}
			if err := config.Save(target, config.Default()); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "path": target})
			}
			fmt.Fprintf(a.Out, "Wrote starter config to %s\n", target)
			return nil
		},
	}
	initCmd.Flags().BoolVar(&forceInit, "force", false, "Overwrite existing config file")
	cfgCmd.AddCommand(initCmd)
	root.AddCommand(cfgCmd)

	// version
	root.AddCommand(&cobra.Command{
		Use:   "version",
		Short: "Print bit build version",
		RunE: func(cmd *cobra.Command, args []string) error {
			info := map[string]string{
				"version":    Version,
				"commit":     Commit,
				"build_date": BuildDate,
			}
			if a.wantsStructured() {
				return a.emitStructured(info)
			}
			fmt.Fprintf(a.Out, "bit %s (%s, built %s)\n", Version, Commit, BuildDate)
			return nil
		},
	})
}
