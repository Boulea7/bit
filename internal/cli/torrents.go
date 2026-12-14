package cli

import (
	"context"
	"encoding/json"
	"fmt"
	"strconv"
	"strings"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/spf13/cobra"
)

func (a *App) addTorrentCommands(root *cobra.Command) {
	// list
	var (
		state, category, tag, query, sortField string
		reverse, allProfiles                   bool
		limit, offset                          int
	)
	listCmd := &cobra.Command{
		Use:     "list",
		Aliases: []string{"ls"},
		Short:   "List torrents from one or all profiles",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			prof := a.Flags.Profile
			if allProfiles {
				prof = "all"
			}
			items, errs, err := mgr.ListTorrents(cmd.Context(), prof, core.ListFilter{
				State:    state,
				Category: category,
				Tag:      tag,
				Query:    query,
				Sort:     sortField,
				Reverse:  reverse,
				Limit:    limit,
				Offset:   offset,
			})
			if err != nil {
				return err
			}
			if a.Flags.Quiet {
				for _, it := range items {
					fmt.Fprintln(a.Out, it.Hash)
				}
				return nil
			}
			if a.wantsStructured() {
				if a.Flags.Compact {
					compact := make([]core.TorrentCompact, len(items))
					for i, it := range items {
						compact[i] = it.Compact()
					}
					return a.emitStructured(compact)
				}
				return a.emitStructured(items)
			}
			rows := make([][]string, 0, len(items))
			for _, it := range items {
				priv := "pub"
				if it.Private {
					priv = "PT"
				}
				rows = append(rows, []string{
					it.Profile,
					shortHash(it.Hash),
					string(it.State),
					fmt.Sprintf("%.1f%%", it.Progress*100),
					formatBytes(it.Size),
					formatSpeed(it.DownloadSpeed),
					formatSpeed(it.UploadSpeed),
					fmt.Sprintf("%.2f", it.Ratio),
					priv,
					truncate(it.Name, 56),
				})
			}
			a.printTable([]string{"PROFILE", "HASH", "STATE", "PROG", "SIZE", "DL", "UP", "RATIO", "TYPE", "NAME"}, rows)
			for p, msg := range errs {
				fmt.Fprintf(a.ErrOut, "warning [%s]: %s\n", p, msg)
			}
			return nil
		},
	}
	listCmd.Flags().StringVar(&state, "state", "", "Filter by state (downloading, seeding, stopped, active, completed, error)")
	listCmd.Flags().StringVar(&category, "category", "", "Filter by category")
	listCmd.Flags().StringVar(&tag, "tag", "", "Filter by tag")
	listCmd.Flags().StringVar(&query, "query", "", "Filter by name substring")
	listCmd.Flags().StringVar(&sortField, "sort", "name", "Sort field (name, size, progress, ratio, dl_speed, up_speed, added_at, priority)")
	listCmd.Flags().BoolVar(&reverse, "reverse", false, "Reverse sort order")
	listCmd.Flags().IntVar(&limit, "limit", 0, "Maximum torrents to display")
	listCmd.Flags().IntVar(&offset, "offset", 0, "Pagination offset")
	listCmd.Flags().BoolVar(&allProfiles, "all-profiles", false, "Aggregate torrents across all configured profiles")
	root.AddCommand(listCmd)

	// get / inspect
	var incFiles, incTrackers, incPeers, incPieces, incStream bool
	getCmd := &cobra.Command{
		Use:     "get <hash>",
		Aliases: []string{"inspect", "show"},
		Short:   "Inspect detailed properties of a single torrent",
		Args:    cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			t, err := b.GetTorrent(cmd.Context(), args[0])
			if err != nil {
				return err
			}
			bundle := map[string]any{"torrent": t}
			if incFiles {
				if f, err := b.GetFiles(cmd.Context(), t.Hash); err == nil {
					bundle["files"] = f
				}
			}
			if incTrackers {
				if tr, err := b.GetTrackers(cmd.Context(), t.Hash); err == nil {
					bundle["trackers"] = tr
				}
			}
			if incPeers {
				if p, err := b.GetPeers(cmd.Context(), t.Hash); err == nil {
					bundle["peers"] = p
				}
			}
			if incPieces {
				if ps, err := b.GetPieceStates(cmd.Context(), t.Hash); err == nil {
					bundle["piece_states"] = ps
				}
			}
			if incStream {
				if sb, ok := b.(core.StreamBackend); ok {
					if u, err := sb.StreamURL(cmd.Context(), t.Hash, 0); err == nil {
						bundle["stream_url"] = u
					}
				}
			}
			if a.wantsStructured() {
				return a.emitStructured(bundle)
			}
			fmt.Fprintf(a.Out, "Name:      %s\nHash:      %s\nProfile:   %s (%s)\nState:     %s (%.1f%%)\nSize:      %s\nSpeed:     DL %s | UP %s\nRatio:     %.3f\nPrivate:   %v\nCategory:  %s\nTags:      %s\nSavePath:  %s\nTracker:   %s\n",
				t.Name, t.Hash, t.Profile, t.BackendKind, t.State, t.Progress*100, formatBytes(t.Size),
				formatSpeed(t.DownloadSpeed), formatSpeed(t.UploadSpeed), t.Ratio, t.Private,
				t.Category, strings.Join(t.Tags, ", "), t.SavePath, t.Tracker)
			return nil
		},
	}
	getCmd.Flags().BoolVar(&incFiles, "files", false, "Include file listing")
	getCmd.Flags().BoolVar(&incTrackers, "trackers", false, "Include trackers (passkeys redacted)")
	getCmd.Flags().BoolVar(&incPeers, "peers", false, "Include connected peers")
	getCmd.Flags().BoolVar(&incPieces, "pieces", false, "Include piece states")
	getCmd.Flags().BoolVar(&incStream, "stream-url", false, "Include HTTP range streaming URL if supported")
	root.AddCommand(getCmd)

	// add
	var addOpts core.AddOptions
	var tagsCSV string
	var autoTMMSet, autoTMMVal bool
	addCmd := &cobra.Command{
		Use:   "add <magnet-or-torrent-or-url>",
		Short: "Add a torrent with smart routing and BEP 27 PT compliance protection",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			addOpts.Source = args[0]
			if tagsCSV != "" {
				for _, t := range strings.Split(tagsCSV, ",") {
					if s := strings.TrimSpace(t); s != "" {
						addOpts.Tags = append(addOpts.Tags, s)
					}
				}
			}
			if autoTMMSet {
				addOpts.AutoTMM = &autoTMMVal
			}
			res, err := mgr.AddTorrentSmart(cmd.Context(), a.Flags.Profile, addOpts)
			if err != nil {
				return err
			}
			if a.Flags.Quiet {
				fmt.Fprintln(a.Out, res.Hash)
				return nil
			}
			if a.wantsStructured() {
				return a.emitStructured(res)
			}
			fmt.Fprintf(a.Out, "Added to %s (%s) via %s: %s %s\n", res.Profile, res.BackendKind, res.RoutedBy, shortHash(res.Hash), res.Name)
			for _, w := range res.Warnings {
				fmt.Fprintf(a.ErrOut, "warning: %s\n", w)
			}
			return nil
		},
	}
	addCmd.Flags().StringVar(&addOpts.SavePath, "save-path", "", "Download directory")
	addCmd.Flags().StringVar(&addOpts.Category, "category", "", "Category name")
	addCmd.Flags().StringVar(&tagsCSV, "tags", "", "Comma-separated tags")
	addCmd.Flags().BoolVar(&addOpts.Paused, "paused", false, "Add in stopped/paused state")
	addCmd.Flags().BoolVar(&addOpts.Sequential, "sequential", false, "Enable sequential piece download")
	addCmd.Flags().BoolVar(&addOpts.FirstLastPiecePrio, "first-last", false, "Prioritize first and last pieces")
	addCmd.Flags().BoolVar(&addOpts.SkipChecking, "skip-checking", false, "Skip hash checking")
	addCmd.Flags().BoolVar(&autoTMMVal, "auto-tmm", false, "Set Automatic Torrent Management")
	addCmd.Flags().StringVar(&addOpts.ContentLayout, "content-layout", "", "Content layout (Original, Subfolder, NoSubfolder)")
	addCmd.Flags().Int64Var(&addOpts.DownloadLimit, "dl-limit", 0, "Download speed limit in bytes/sec")
	addCmd.Flags().Int64Var(&addOpts.UploadLimit, "up-limit", 0, "Upload speed limit in bytes/sec")
	addCmd.Flags().Float64Var(&addOpts.RatioLimit, "ratio-limit", 0, "Share ratio limit")
	addCmd.Flags().Int64Var(&addOpts.SeedingTimeLimit, "seed-time", 0, "Seeding time limit in minutes")
	addCmd.Flags().StringVar(&addOpts.Rename, "rename", "", "Custom display name")
	addCmd.Flags().BoolVar(&addOpts.AllowPrivateNative, "allow-private-native", false, "Allow private torrent on non-whitelisted engine (self-hosted trackers only)")
	addCmd.PreRun = func(cmd *cobra.Command, args []string) {
		autoTMMSet = cmd.Flags().Changed("auto-tmm")
	}
	root.AddCommand(addCmd)

	// Simple batch actions: start, stop, recheck, reannounce
	addBatchCmd := func(use string, aliases []string, short string, fn func(context.Context, core.Backend, []string) error) {
		root.AddCommand(&cobra.Command{
			Use:     use + " <hash...>",
			Aliases: aliases,
			Short:   short,
			Args:    cobra.MinimumNArgs(1),
			RunE: func(cmd *cobra.Command, args []string) error {
				b, err := a.backend()
				if err != nil {
					return err
				}
				if err := fn(cmd.Context(), b, args); err != nil {
					return err
				}
				if a.wantsStructured() {
					return a.emitStructured(map[string]any{"ok": true, "action": use, "hashes": args})
				}
				fmt.Fprintf(a.Out, "%s: %d torrent(s)\n", use, len(args))
				return nil
			},
		})
	}
	addBatchCmd("start", []string{"resume"}, "Start or resume torrents", func(ctx context.Context, b core.Backend, h []string) error { return b.StartTorrents(ctx, h) })
	addBatchCmd("stop", []string{"pause"}, "Stop or pause torrents", func(ctx context.Context, b core.Backend, h []string) error { return b.StopTorrents(ctx, h) })
	addBatchCmd("recheck", []string{"verify"}, "Force hash verification on torrents", func(ctx context.Context, b core.Backend, h []string) error { return b.RecheckTorrents(ctx, h) })
	addBatchCmd("reannounce", nil, "Force tracker reannounce on torrents", func(ctx context.Context, b core.Backend, h []string) error { return b.ReannounceTorrents(ctx, h) })

	// remove (with dry-run and confirmation gate)
	var deleteFiles, dryRun, confirm bool
	rmCmd := &cobra.Command{
		Use:     "remove <hash...>",
		Aliases: []string{"rm", "delete"},
		Short:   "Remove torrents with optional file deletion and H&R safety confirmation",
		Args:    cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			preview, err := mgr.PreviewDelete(cmd.Context(), a.Flags.Profile, args, deleteFiles)
			if err != nil {
				return err
			}
			if dryRun {
				if a.wantsStructured() {
					return a.emitStructured(map[string]any{"dry_run": true, "preview": preview})
				}
				fmt.Fprintf(a.Out, "Dry-run remove (%d targets, delete_files=%v)\n", len(preview.Targets), deleteFiles)
				for _, p := range preview.Protected {
					fmt.Fprintf(a.Out, "  PROTECTED: %s\n", p)
				}
				for _, w := range preview.Warnings {
					fmt.Fprintf(a.Out, "  WARNING:   %s\n", w)
				}
				return nil
			}
			needsConfirm := (deleteFiles && mgr.Config().Safety.RequireDeleteConfirm) || len(preview.Protected) > 0
			if needsConfirm && !confirm {
				return core.NewConfirmationRequiredError("remove")
			}
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.RemoveTorrents(cmd.Context(), args, deleteFiles); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "removed": len(args), "delete_files": deleteFiles})
			}
			fmt.Fprintf(a.Out, "Removed %d torrent(s) (delete_files=%v)\n", len(args), deleteFiles)
			return nil
		},
	}
	rmCmd.Flags().BoolVar(&deleteFiles, "delete-files", false, "Also delete downloaded data on disk")
	rmCmd.Flags().BoolVar(&dryRun, "dry-run", false, "Preview targets and H&R warnings without deleting")
	rmCmd.Flags().BoolVar(&confirm, "confirm", false, "Confirm destructive deletion or removal of protected tasks")
	root.AddCommand(rmCmd)

	// files & file-prio
	root.AddCommand(&cobra.Command{
		Use:   "files <hash>",
		Short: "List files inside a torrent",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			files, err := b.GetFiles(cmd.Context(), args[0])
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(files)
			}
			rows := make([][]string, 0, len(files))
			for _, f := range files {
				rows = append(rows, []string{
					strconv.Itoa(f.Index),
					fmt.Sprintf("%.1f%%", f.Progress*100),
					formatBytes(f.Size),
					fmt.Sprintf("%d", f.Priority),
					f.Path,
				})
			}
			a.printTable([]string{"IDX", "PROG", "SIZE", "PRIO", "PATH"}, rows)
			return nil
		},
	})

	var idxCSV, prioName string
	fpCmd := &cobra.Command{
		Use:   "file-prio <hash>",
		Short: "Set per-file download priority (skip, normal, high, max)",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			indices := make([]int, 0)
			for _, part := range strings.Split(idxCSV, ",") {
				if n, pErr := strconv.Atoi(strings.TrimSpace(part)); pErr == nil {
					indices = append(indices, n)
				}
			}
			prio := parseFilePriority(prioName)
			if err := b.SetFilePriority(cmd.Context(), args[0], indices, prio); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "indices": indices, "priority": prio})
			}
			fmt.Fprintf(a.Out, "Updated %d file(s) to priority %s\n", len(indices), prioName)
			return nil
		},
	}
	fpCmd.Flags().StringVar(&idxCSV, "indices", "", "Comma-separated file indices")
	fpCmd.Flags().StringVar(&prioName, "priority", "normal", "Priority: skip (0), normal (1), high (6), max (7)")
	_ = fpCmd.MarkFlagRequired("indices")
	root.AddCommand(fpCmd)

	// trackers, peers, pieces, stream
	trackersCmd := &cobra.Command{
		Use:   "trackers <hash>",
		Short: "List or manage trackers on a torrent (passkeys automatically redacted)",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			trs, err := b.GetTrackers(cmd.Context(), args[0])
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(trs)
			}
			rows := make([][]string, 0, len(trs))
			for _, tr := range trs {
				rows = append(rows, []string{strconv.Itoa(tr.Tier), tr.Status, strconv.Itoa(tr.NumSeeds), tr.URL, tr.Message})
			}
			a.printTable([]string{"TIER", "STATUS", "SEEDS", "URL", "MESSAGE"}, rows)
			return nil
		},
	}
	trackersCmd.AddCommand(&cobra.Command{
		Use:   "add <hash> <url...>",
		Short: "Add tracker URLs to a torrent",
		Args:  cobra.MinimumNArgs(2),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.AddTrackers(cmd.Context(), args[0], args[1:]); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true})
			}
			fmt.Fprintln(a.Out, "Trackers added.")
			return nil
		},
	})
	trackersCmd.AddCommand(&cobra.Command{
		Use:   "remove <hash> <url...>",
		Short: "Remove tracker URLs from a torrent",
		Args:  cobra.MinimumNArgs(2),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.RemoveTrackers(cmd.Context(), args[0], args[1:]); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true})
			}
			fmt.Fprintln(a.Out, "Trackers removed.")
			return nil
		},
	})
	root.AddCommand(trackersCmd)

	root.AddCommand(&cobra.Command{
		Use:   "peers <hash>",
		Short: "List connected swarm peers",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			peers, err := b.GetPeers(cmd.Context(), args[0])
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(peers)
			}
			rows := make([][]string, 0, len(peers))
			for _, p := range peers {
				rows = append(rows, []string{p.Address, p.Client, fmt.Sprintf("%.1f%%", p.Progress*100), formatSpeed(p.DownloadSpeed), formatSpeed(p.UploadSpeed), p.Flags})
			}
			a.printTable([]string{"ADDRESS", "CLIENT", "PROG", "DL", "UP", "FLAGS"}, rows)
			return nil
		},
	})

	var streamIdx int
	streamCmd := &cobra.Command{
		Use:   "stream <hash>",
		Short: "Print HTTP Range streaming URL for a torrent file (native engine or rqbit)",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			sb, ok := b.(core.StreamBackend)
			if !ok {
				return core.NewUnsupportedError(b.Kind(), "HTTP streaming")
			}
			u, err := sb.StreamURL(cmd.Context(), args[0], streamIdx)
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"stream_url": u, "file_index": streamIdx})
			}
			fmt.Fprintln(a.Out, u)
			return nil
		},
	}
	streamCmd.Flags().IntVar(&streamIdx, "file", 0, "File index to stream")
	root.AddCommand(streamCmd)

	// move, rename, queue, limit, toggle
	var moveTo string
	moveCmd := &cobra.Command{
		Use:   "move <hash...>",
		Short: "Move torrent data to a new save directory",
		Args:  cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.SetLocation(cmd.Context(), args, moveTo); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "location": moveTo})
			}
			fmt.Fprintf(a.Out, "Moved %d torrent(s) to %s\n", len(args), moveTo)
			return nil
		},
	}
	moveCmd.Flags().StringVar(&moveTo, "to", "", "Target directory")
	_ = moveCmd.MarkFlagRequired("to")
	root.AddCommand(moveCmd)

	var newName string
	renameCmd := &cobra.Command{
		Use:   "rename <hash>",
		Short: "Rename a torrent display title",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.RenameTorrent(cmd.Context(), args[0], newName); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "name": newName})
			}
			fmt.Fprintf(a.Out, "Renamed torrent to %s\n", newName)
			return nil
		},
	}
	renameCmd.Flags().StringVar(&newName, "name", "", "New torrent name")
	_ = renameCmd.MarkFlagRequired("name")
	root.AddCommand(renameCmd)

	root.AddCommand(&cobra.Command{
		Use:   "queue <top|up|down|bottom> <hash...>",
		Short: "Adjust torrent queue priority",
		Args:  cobra.MinimumNArgs(2),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.SetQueuePriority(cmd.Context(), args[1:], core.QueueAction(strings.ToLower(args[0]))); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "action": args[0]})
			}
			fmt.Fprintf(a.Out, "Queue priority updated (%s)\n", args[0])
			return nil
		},
	})

	var limDL, limUP, limSeed int64
	var limRatio float64
	limitCmd := &cobra.Command{
		Use:   "limit <hash...>",
		Short: "Set per-torrent download/upload/ratio/seeding-time limits",
		Args:  cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			var opts core.LimitOptions
			if cmd.Flags().Changed("dl") {
				opts.DownloadLimit = &limDL
			}
			if cmd.Flags().Changed("up") {
				opts.UploadLimit = &limUP
			}
			if cmd.Flags().Changed("ratio") {
				opts.RatioLimit = &limRatio
			}
			if cmd.Flags().Changed("seed-time") {
				opts.SeedingTimeLimit = &limSeed
			}
			if err := b.SetTorrentLimits(cmd.Context(), args, opts); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true})
			}
			fmt.Fprintln(a.Out, "Updated torrent limits.")
			return nil
		},
	}
	limitCmd.Flags().Int64Var(&limDL, "dl", 0, "Download limit bytes/sec (0 = unlimited)")
	limitCmd.Flags().Int64Var(&limUP, "up", 0, "Upload limit bytes/sec (0 = unlimited)")
	limitCmd.Flags().Float64Var(&limRatio, "ratio", 0, "Share ratio limit")
	limitCmd.Flags().Int64Var(&limSeed, "seed-time", 0, "Seeding time limit in minutes")
	root.AddCommand(limitCmd)

	var flSeq, flFirstLast, flForce, flSuper, flAutoTMM bool
	toggleCmd := &cobra.Command{
		Use:   "toggle <hash...>",
		Short: "Toggle sequential, first-last piece prio, force-start, super-seeding, or auto-tmm",
		Args:  cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			var fl core.FlagOptions
			if cmd.Flags().Changed("sequential") {
				fl.Sequential = &flSeq
			}
			if cmd.Flags().Changed("first-last") {
				fl.FirstLastPrio = &flFirstLast
			}
			if cmd.Flags().Changed("force-start") {
				fl.ForceStart = &flForce
			}
			if cmd.Flags().Changed("super-seeding") {
				fl.SuperSeeding = &flSuper
			}
			if cmd.Flags().Changed("auto-tmm") {
				fl.AutoTMM = &flAutoTMM
			}
			if err := b.SetTorrentFlags(cmd.Context(), args, fl); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true})
			}
			fmt.Fprintln(a.Out, "Updated torrent flags.")
			return nil
		},
	}
	toggleCmd.Flags().BoolVar(&flSeq, "sequential", false, "Set sequential download")
	toggleCmd.Flags().BoolVar(&flFirstLast, "first-last", false, "Set first/last piece priority")
	toggleCmd.Flags().BoolVar(&flForce, "force-start", false, "Set force start")
	toggleCmd.Flags().BoolVar(&flSuper, "super-seeding", false, "Set super seeding")
	toggleCmd.Flags().BoolVar(&flAutoTMM, "auto-tmm", false, "Set Automatic Torrent Management")
	root.AddCommand(toggleCmd)

	// watch (agent-friendly NDJSON progress streaming)
	var watchInterval, watchTimeout time.Duration
	var untilComplete bool
	watchCmd := &cobra.Command{
		Use:   "watch <hash>",
		Short: "Stream live torrent progress events (NDJSON with --jsonl/--json)",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			ctx := cmd.Context()
			if watchTimeout > 0 {
				var cancel context.CancelFunc
				ctx, cancel = context.WithTimeout(ctx, watchTimeout)
				defer cancel()
			}
			ticker := time.NewTicker(watchInterval)
			defer ticker.Stop()

			for {
				t, err := b.GetTorrent(ctx, args[0])
				if err != nil {
					return err
				}
				if a.wantsStructured() {
					_ = json.NewEncoder(a.Out).Encode(t.Compact())
				} else {
					fmt.Fprintf(a.Out, "[%s] %s %.1f%% DL:%s UP:%s ETA:%ds\n",
						time.Now().Format("15:04:05"), t.State, t.Progress*100, formatSpeed(t.DownloadSpeed), formatSpeed(t.UploadSpeed), t.ETA)
				}
				if untilComplete && t.Progress >= 1.0 {
					return nil
				}
				select {
				case <-ctx.Done():
					return nil
				case <-ticker.C:
				}
			}
		},
	}
	watchCmd.Flags().DurationVar(&watchInterval, "interval", time.Second, "Polling interval")
	watchCmd.Flags().DurationVar(&watchTimeout, "timeout", 0, "Optional max watch duration")
	watchCmd.Flags().BoolVar(&untilComplete, "until-complete", true, "Exit automatically once progress reaches 100%")
	root.AddCommand(watchCmd)
}

func parseFilePriority(s string) core.FilePriority {
	switch strings.ToLower(strings.TrimSpace(s)) {
	case "0", "skip", "none":
		return core.PrioritySkip
	case "6", "high":
		return core.PriorityHigh
	case "7", "max", "maximum":
		return core.PriorityMax
	default:
		return core.PriorityNormal
	}
}
