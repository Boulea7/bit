package cli

import (
	"context"
	"fmt"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/rss"
	"github.com/Boulea7/bit/internal/search"
	"github.com/spf13/cobra"
)

func (a *App) addDiscoverCommands(root *cobra.Command) {
	// search
	var (
		cat, indexersCSV, prefRes, prefSrc, prefCodec string
		freeleechOnly, includeQB, addTop              bool
		minSeeders, limit                             int
	)
	searchCmd := &cobra.Command{
		Use:   "search <query>",
		Short: "Search Torznab/Prowlarr/public indexers and qBittorrent plugins with quality ranking",
		Args:  cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			var remotes []core.RemoteSearchBackend
			if includeQB {
				for _, name := range mgr.ProfileNames() {
					if b, err := mgr.Backend(name); err == nil {
						if rsb, ok := b.(core.RemoteSearchBackend); ok {
							remotes = append(remotes, rsb)
						}
					}
				}
			}
			var idxFilter []string
			if indexersCSV != "" {
				idxFilter = strings.Split(indexersCSV, ",")
			}
			agg := search.NewAggregator(mgr.Config().Indexers, remotes...)
			resp, err := agg.Search(cmd.Context(), search.QueryOptions{
				Query:            strings.Join(args, " "),
				Category:         cat,
				Indexers:         idxFilter,
				PreferResolution: prefRes,
				PreferSource:     prefSrc,
				PreferCodec:      prefCodec,
				FreeleechOnly:    freeleechOnly,
				FreeleechBonus:   true,
				MinSeeders:       minSeeders,
				Limit:            limit,
				RedactSecrets:    !addTop,
			})
			if err != nil {
				return err
			}

			if addTop && len(resp.Results) > 0 {
				top := resp.Results[0]
				src := top.MagnetURI
				if src == "" {
					src = top.DownloadURL
				}
				addRes, addErr := mgr.AddTorrentSmart(cmd.Context(), a.Flags.Profile, core.AddOptions{Source: src})
				if addErr != nil {
					return addErr
				}
				// Redact before displaying.
				for i := range resp.Results {
					resp.Results[i].DownloadURL = core.RedactURL(resp.Results[i].DownloadURL)
					resp.Results[i].MagnetURI = core.RedactMagnet(resp.Results[i].MagnetURI)
				}
				if a.wantsStructured() {
					return a.emitStructured(map[string]any{"added": addRes, "selected": resp.Results[0]})
				}
				fmt.Fprintf(a.Out, "Enqueued top hit to %s: %s\n", addRes.Profile, resp.Results[0].Title)
				return nil
			}

			if a.wantsStructured() {
				return a.emitStructured(resp)
			}
			rows := make([][]string, 0, len(resp.Results))
			for i, r := range resp.Results {
				qual := "-"
				if r.Release != nil {
					parts := []string{}
					if r.Release.Resolution != "" {
						parts = append(parts, r.Release.Resolution)
					}
					if r.Release.Source != "" {
						parts = append(parts, r.Release.Source)
					}
					if r.Release.VideoCodec != "" {
						parts = append(parts, r.Release.VideoCodec)
					}
					if len(parts) > 0 {
						qual = strings.Join(parts, "/")
					}
				}
				fl := ""
				if r.Freeleech {
					fl = "FREE"
				}
				rows = append(rows, []string{
					strconv.Itoa(i + 1),
					fmt.Sprintf("%.0f", r.Score),
					r.Indexer,
					strconv.Itoa(r.Seeders),
					formatBytes(r.Size),
					qual,
					fl,
					truncate(r.Title, 54),
				})
			}
			a.printTable([]string{"#", "SCORE", "INDEXER", "SEED", "SIZE", "QUALITY", "PROMO", "TITLE"}, rows)
			return nil
		},
	}
	searchCmd.Flags().StringVar(&cat, "category", "", "Category filter")
	searchCmd.Flags().StringVar(&indexersCSV, "indexers", "", "Comma-separated indexer names")
	searchCmd.Flags().StringVar(&prefRes, "prefer-res", "", "Preferred resolution (2160p, 1080p)")
	searchCmd.Flags().StringVar(&prefSrc, "prefer-source", "", "Preferred source (BDMV, REMUX, BluRay, WEB-DL)")
	searchCmd.Flags().StringVar(&prefCodec, "prefer-codec", "", "Preferred video codec (HEVC, AV1, AVC)")
	searchCmd.Flags().BoolVar(&freeleechOnly, "freeleech", false, "Only show freeleech hits")
	searchCmd.Flags().IntVar(&minSeeders, "min-seeders", 0, "Minimum seeders")
	searchCmd.Flags().IntVar(&limit, "limit", 20, "Maximum results")
	searchCmd.Flags().BoolVar(&includeQB, "include-qb", false, "Include qBittorrent search plugins")
	searchCmd.Flags().BoolVar(&addTop, "add-top", false, "Automatically enqueue the highest-ranked hit")
	root.AddCommand(searchCmd)

	// rss
	rssCmd := &cobra.Command{
		Use:   "rss",
		Short: "Manage RSS feeds and auto-download rules (local or qBittorrent)",
	}
	rssCmd.AddCommand(&cobra.Command{
		Use:   "list",
		Short: "List configured local RSS feeds and auto-download rules",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			cfg := mgr.Config()
			feeds := make([]core.RSSFeed, len(cfg.RSSFeeds))
			for i, f := range cfg.RSSFeeds {
				f.URL = core.RedactURL(f.URL)
				feeds[i] = f
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"feeds": feeds, "rules": cfg.RSSRules})
			}
			fmt.Fprintf(a.Out, "Configured %d feed(s) and %d auto-download rule(s).\n", len(feeds), len(cfg.RSSRules))
			return nil
		},
	})
	var rssDryRun bool
	rssRun := &cobra.Command{
		Use:   "run",
		Short: "Evaluate local RSS auto-download rules",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			cfg := mgr.Config()
			rm := rss.NewManager(filepath.Join(cfg.Daemon.StateDir, "rss_history.json"))
			matches, err := rm.RunRules(cmd.Context(), cfg.RSSFeeds, cfg.RSSRules, rssDryRun, func(ctx context.Context, rule core.RSSRule, item core.RSSItem) error {
				src := item.MagnetURI
				if src == "" {
					src = item.TorrentURL
				}
				_, addErr := mgr.AddTorrentSmart(ctx, rule.TargetProfile, core.AddOptions{
					Source:   src,
					Category: rule.AssignedCategory,
					Tags:     rule.Tags,
					SavePath: rule.SavePath,
					Paused:   rule.AddPaused,
				})
				return addErr
			})
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(matches)
			}
			fmt.Fprintf(a.Out, "Matched %d RSS item(s) (dry_run=%v)\n", len(matches), rssDryRun)
			return nil
		},
	}
	rssRun.Flags().BoolVar(&rssDryRun, "dry-run", true, "Preview matched items without enqueueing")
	rssCmd.AddCommand(rssRun)
	root.AddCommand(rssCmd)

	// cross-seed
	csCmd := &cobra.Command{
		Use:   "cross-seed",
		Short: "Plan safe hardlink cross-seeding across private trackers",
	}
	csCmd.AddCommand(&cobra.Command{
		Use:   "plan",
		Short: "Check completion and emit safe hardlink cross-seed steps",
		RunE: func(cmd *cobra.Command, args []string) error {
			mgr, err := a.manager()
			if err != nil {
				return err
			}
			prof := a.Flags.Profile
			if prof == "" {
				prof = "all"
			}
			plan, err := mgr.PlanCrossSeed(cmd.Context(), prof)
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(plan)
			}
			rows := make([][]string, 0, len(plan))
			for _, c := range plan {
				ready := "YES"
				note := c.RecommendedStep
				if !c.Ready {
					ready = "BLOCKED"
					note = strings.Join(c.Blockers, "; ")
				}
				rows = append(rows, []string{c.SourceProfile, shortHash(c.SourceHash), ready, formatBytes(c.Size), truncate(c.Name, 36), truncate(note, 52)})
			}
			a.printTable([]string{"PROFILE", "HASH", "READY", "SIZE", "NAME", "NOTE"}, rows)
			return nil
		},
	})
	root.AddCommand(csCmd)
}
