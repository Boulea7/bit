package cli

import (
	"fmt"
	"strconv"
	"strings"

	"github.com/Boulea7/bit/internal/core"
	"github.com/spf13/cobra"
)

func (a *App) addTransferCommands(root *cobra.Command) {
	statusCmd := &cobra.Command{
		Use:     "status",
		Aliases: []string{"stats"},
		Short:   "Show transfer speeds, limits, and health across profiles",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			if a.Flags.Profile != "" && !strings.EqualFold(a.Flags.Profile, "all") {
				b, err := mgr.Backend(a.Flags.Profile)
				if err != nil {
					return err
				}
				st, err := b.GetTransferStats(cmd.Context())
				if err != nil {
					return err
				}
				if a.wantsStructured() {
					return a.emitStructured(st)
				}
				fmt.Fprintf(a.Out, "Profile: %s (%s %s)\nDL: %s (limit %s)\nUP: %s (limit %s)\nAltSpeed: %v | DHT: %d | Torrents: %d active / %d total\n",
					st.Profile, st.BackendKind, st.BackendVersion, formatSpeed(st.DownloadSpeed), formatSpeed(st.DownloadLimit),
					formatSpeed(st.UploadSpeed), formatSpeed(st.UploadLimit), st.AltSpeedEnabled, st.DHTNodes, st.ActiveTorrents, st.TotalTorrents)
				return nil
			}
			health := mgr.Doctor(cmd.Context())
			if a.wantsStructured() {
				return a.emitStructured(health)
			}
			rows := make([][]string, 0, len(health))
			for _, h := range health {
				st := "offline"
				dl, up, cnt := "-", "-", "-"
				if h.Reachable && h.Stats != nil {
					st = "online"
					dl = formatSpeed(h.Stats.DownloadSpeed)
					up = formatSpeed(h.Stats.UploadSpeed)
					cnt = fmt.Sprintf("%d/%d", h.Stats.ActiveTorrents, h.Stats.TotalTorrents)
				}
				wl := "no"
				if h.PTWhitelisted {
					wl = "yes"
				}
				rows = append(rows, []string{h.Name, string(h.Kind), wl, st, dl, up, cnt, h.Version})
			}
			a.printTable([]string{"PROFILE", "KIND", "PT_SAFE", "STATUS", "DL", "UP", "ACT/TOT", "VERSION"}, rows)
			return nil
		},
	}
	root.AddCommand(statusCmd)

	speedCmd := &cobra.Command{
		Use:   "speed",
		Short: "Control global download/upload speed limits and alt-speed mode",
	}
	var gDL, gUP int64
	speedSet := &cobra.Command{
		Use:   "set",
		Short: "Set global speed limits in bytes/sec (0 = unlimited)",
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			var opts core.GlobalLimitOptions
			if cmd.Flags().Changed("dl") {
				opts.DownloadLimit = &gDL
			}
			if cmd.Flags().Changed("up") {
				opts.UploadLimit = &gUP
			}
			if err := b.SetGlobalLimits(cmd.Context(), opts); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true})
			}
			fmt.Fprintln(a.Out, "Global speed limits updated.")
			return nil
		},
	}
	speedSet.Flags().Int64Var(&gDL, "dl", 0, "Global download limit in bytes/sec")
	speedSet.Flags().Int64Var(&gUP, "up", 0, "Global upload limit in bytes/sec")
	speedCmd.AddCommand(speedSet)

	speedCmd.AddCommand(&cobra.Command{
		Use:   "alt-toggle",
		Short: "Toggle alternative speed limits mode",
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			enabled, err := b.ToggleAltSpeed(cmd.Context())
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]bool{"alt_speed_enabled": enabled})
			}
			fmt.Fprintf(a.Out, "Alternative speed limits enabled: %v\n", enabled)
			return nil
		},
	})
	root.AddCommand(speedCmd)

	prefsCmd := &cobra.Command{
		Use:   "prefs",
		Short: "Read or update backend preferences",
	}
	prefsCmd.AddCommand(&cobra.Command{
		Use:   "get",
		Short: "Print backend preferences",
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			p, err := b.GetPreferences(cmd.Context())
			if err != nil {
				return err
			}
			return a.emitStructured(p)
		},
	})
	prefsCmd.AddCommand(&cobra.Command{
		Use:   "set <key=value...>",
		Short: "Update one or more backend preferences",
		Args:  cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			patch := make(map[string]any, len(args))
			for _, kv := range args {
				k, v, ok := strings.Cut(kv, "=")
				if !ok {
					return &core.AppError{Code: core.ErrCodeInvalidInput, Message: "expected key=value, got " + kv}
				}
				patch[k] = parseScalar(v)
			}
			if err := b.SetPreferences(cmd.Context(), patch); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "updated": patch})
			}
			fmt.Fprintln(a.Out, "Preferences updated.")
			return nil
		},
	})
	root.AddCommand(prefsCmd)

	var logLimit int
	logsCmd := &cobra.Command{
		Use:   "logs",
		Short: "Inspect recent backend logs (redacted)",
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			entries, err := b.GetLogs(cmd.Context(), logLimit)
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(entries)
			}
			for _, e := range entries {
				fmt.Fprintf(a.Out, "[%d] %-8s %s\n", e.ID, e.Level, e.Message)
			}
			return nil
		},
	}
	logsCmd.Flags().IntVar(&logLimit, "limit", 50, "Maximum log lines")
	root.AddCommand(logsCmd)
}

func parseScalar(raw string) any {
	if raw == "true" {
		return true
	}
	if raw == "false" {
		return false
	}
	if n, err := strconv.ParseInt(raw, 10, 64); err == nil {
		return n
	}
	if f, err := strconv.ParseFloat(raw, 64); err == nil {
		return f
	}
	return raw
}
