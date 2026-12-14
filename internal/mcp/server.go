package mcp

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/Boulea7/bit/internal/core"
	"github.com/Boulea7/bit/internal/ptguard"
	"github.com/Boulea7/bit/internal/router"
	"github.com/Boulea7/bit/internal/rss"
	"github.com/Boulea7/bit/internal/search"
	"github.com/Boulea7/bit/internal/torrentmeta"
)

// Server wires bit's multi-backend control plane into the MCP protocol layer.
type Server struct {
	proto *ProtocolServer
	mgr   *router.Manager

	// Holds secret-bearing download URLs from recent searches keyed by opaque result_id so LLMs never see raw API keys/passkeys.
	cacheMu     sync.Mutex
	searchCache map[string]cachedSearchHit
	nextHitID   int
}

type cachedSearchHit struct {
	Title     string
	SourceURL string
	Private   bool
	Indexer   string
	CreatedAt time.Time
}

// NewServer constructs a fully registered MCP server for bit.
func NewServer(mgr *router.Manager) *Server {
	instructions := `bit is an Agent-native BitTorrent client and multi-backend control plane.
Safety rules:
1. Private tracker (BEP 27) torrents are blocked on non-whitelisted engines (native/rqbit/aria2) and routed to whitelisted backends (qbittorrent/transmission/deluge/rtorrent). Never attempt to spoof PeerID or User-Agent.
2. Tracker passkeys and indexer API keys are redacted automatically. When enqueueing a private search hit, pass its search_result_id to bit_add_torrent.
3. Always preview destructive deletions with dry_run=true and require explicit user confirmation (confirm=true) before deleting local files or H&R-protected torrents.`

	s := &Server{
		proto:       NewProtocolServer(instructions),
		mgr:         mgr,
		searchCache: make(map[string]cachedSearchHit),
	}
	s.registerTools()
	s.registerResources()
	s.registerPrompts()
	return s
}

// Protocol returns the underlying ProtocolServer for stdio or HTTP serving.
func (s *Server) Protocol() *ProtocolServer {
	return s.proto
}

func (s *Server) registerTools() {
	// 1. bit_status
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_status",
		Description: "Get global transfer speeds, active counts, and health across all configured BitTorrent backend profiles (or one specific profile).",
		InputSchema: objSchema(map[string]any{
			"profile": strProp("Optional profile name; omit to aggregate all configured profiles"),
		}),
		Annotations: ToolAnnotations{Title: "Transfer Status & Health", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			prof := strArg(args, "profile")
			if prof != "" {
				b, err := s.mgr.Backend(prof)
				if err != nil {
					return nil, err
				}
				return b.GetTransferStats(ctx)
			}
			health := s.mgr.Doctor(ctx)
			var dlSpeed, upSpeed int64
			var active, total int
			for _, h := range health {
				if h.Stats != nil {
					dlSpeed += h.Stats.DownloadSpeed
					upSpeed += h.Stats.UploadSpeed
					active += h.Stats.ActiveTorrents
					total += h.Stats.TotalTorrents
				}
			}
			return map[string]any{
				"total_download_speed": dlSpeed,
				"total_upload_speed":   upSpeed,
				"active_torrents":      active,
				"total_torrents":       total,
				"profiles":             health,
			}, nil
		},
	})

	// 2. bit_profiles
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_profiles",
		Description: "List configured BitTorrent profiles, capability matrices, PT whitelist status, and routing rules.",
		InputSchema: objSchema(map[string]any{
			"ping": boolProp("If true, actively ping every backend (doctor check)"),
		}),
		Annotations: ToolAnnotations{Title: "List Profiles & Routing", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			cfg := s.mgr.Config()
			if boolArg(args, "ping", true) {
				return map[string]any{
					"default_profile": cfg.DefaultProfile,
					"profiles":        s.mgr.Doctor(ctx),
					"routing_rules":   cfg.RoutingRules,
				}, nil
			}
			return map[string]any{
				"default_profile": cfg.DefaultProfile,
				"profiles":        cfg.Profiles,
				"routing_rules":   cfg.RoutingRules,
			}, nil
		},
	})

	// 3. bit_list_torrents
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_list_torrents",
		Description: "List torrents from one profile or across all profiles ('all'). Defaults to compact token-saving output with pagination.",
		InputSchema: objSchema(map[string]any{
			"profile":  strProp("Profile name or 'all' (defaults to default_profile)"),
			"state":    strProp("Filter by state: all, downloading, seeding, stopped, paused, active, completed, error"),
			"category": strProp("Filter by category name"),
			"tag":      strProp("Filter by tag"),
			"query":    strProp("Substring match on torrent name"),
			"sort":     strProp("Sort field: name, size, progress, ratio, dl_speed, up_speed, added_at, priority"),
			"reverse":  boolProp("Reverse sort order"),
			"limit":    intProp("Max torrents to return (default 30)"),
			"offset":   intProp("Pagination offset"),
			"compact":  boolProp("Return compact token-efficient summaries (default true)"),
		}),
		Annotations: ToolAnnotations{Title: "List Torrents", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			prof := strArg(args, "profile")
			limit := intArg(args, "limit", 30)
			items, errs, err := s.mgr.ListTorrents(ctx, prof, core.ListFilter{
				State:    strArg(args, "state"),
				Category: strArg(args, "category"),
				Tag:      strArg(args, "tag"),
				Query:    strArg(args, "query"),
				Sort:     strArg(args, "sort"),
				Reverse:  boolArg(args, "reverse", false),
				Limit:    limit,
				Offset:   intArg(args, "offset", 0),
			})
			if err != nil {
				return nil, err
			}
			compact := boolArg(args, "compact", true)
			if compact {
				out := make([]core.TorrentCompact, len(items))
				for i, it := range items {
					out[i] = it.Compact()
				}
				return map[string]any{"count": len(out), "torrents": out, "errors": errs}, nil
			}
			return map[string]any{"count": len(items), "torrents": items, "errors": errs}, nil
		},
	})

	// 4. bit_inspect_torrent
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_inspect_torrent",
		Description: "Inspect detailed properties of a single torrent, optionally including files, trackers (passkeys redacted), peers, piece states, and HTTP stream URLs.",
		InputSchema: objSchemaReq(map[string]any{
			"hash":    strProp("Torrent infohash (full or prefix)"),
			"profile": strProp("Profile name (optional)"),
			"include": arrStrProp("Optional sections to include: files, trackers, peers, pieces, stream_url"),
		}, []string{"hash"}),
		Annotations: ToolAnnotations{Title: "Inspect Torrent", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			hash := strArg(args, "hash")
			b, err := s.mgr.Backend(strArg(args, "profile"))
			if err != nil {
				return nil, err
			}
			t, err := b.GetTorrent(ctx, hash)
			if err != nil {
				return nil, err
			}
			res := map[string]any{"torrent": t}
			for _, inc := range strSliceArg(args, "include") {
				switch strings.ToLower(inc) {
				case "files":
					if f, err := b.GetFiles(ctx, t.Hash); err == nil {
						res["files"] = f
					}
				case "trackers":
					if tr, err := b.GetTrackers(ctx, t.Hash); err == nil {
						res["trackers"] = tr
					}
				case "peers":
					if p, err := b.GetPeers(ctx, t.Hash); err == nil {
						if len(p) > 50 {
							p = p[:50]
						}
						res["peers"] = p
					}
				case "pieces":
					if ps, err := b.GetPieceStates(ctx, t.Hash); err == nil {
						res["piece_summary"] = summarizePieces(ps)
					}
				case "stream_url":
					if sb, ok := b.(core.StreamBackend); ok {
						if u, err := sb.StreamURL(ctx, t.Hash, 0); err == nil {
							res["stream_url_file_0"] = u
						}
					}
				}
			}
			return res, nil
		},
	})

	// 5. bit_add_torrent
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_add_torrent",
		Description: "Add a torrent from a magnet URI, .torrent file path, HTTP URL, or opaque search_result_id from bit_search. Automatically applies routing rules and BEP 27 private tracker protection.",
		InputSchema: objSchema(map[string]any{
			"source":               strProp("Magnet URI, local .torrent path, or HTTP(S) URL"),
			"search_result_id":     strProp("Opaque result_id returned by bit_search (safe for private indexers)"),
			"profile":              strProp("Optional explicit target profile; omit for smart routing"),
			"save_path":            strProp("Download directory"),
			"category":             strProp("Category name"),
			"tags":                 arrStrProp("Tags to attach"),
			"paused":               boolProp("Add in stopped/paused state (recommended before cross-seed recheck)"),
			"sequential":           boolProp("Enable sequential piece download"),
			"first_last_prio":      boolProp("Prioritize first and last pieces"),
			"skip_checking":        boolProp("Skip hash check on add"),
			"download_limit":       intProp("Per-torrent download limit in bytes/sec"),
			"upload_limit":         intProp("Per-torrent upload limit in bytes/sec"),
			"ratio_limit":          numProp("Stop seeding at this share ratio"),
			"seeding_time_limit":   intProp("Stop seeding after N minutes"),
			"rename":               strProp("Custom display name"),
			"allow_private_native": boolProp("Override BEP 27 guard ONLY for self-hosted private trackers without client whitelists"),
		}),
		Annotations: ToolAnnotations{Title: "Add Torrent", DestructiveHint: false},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			source := strArg(args, "source")
			if rid := strArg(args, "search_result_id"); rid != "" {
				hit, ok := s.lookupSearchHit(rid)
				if !ok {
					return nil, core.NewNotFoundError("search_result_id", rid)
				}
				source = hit.SourceURL
			}
			if source == "" {
				return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "provide either source or search_result_id"}
			}
			opts := core.AddOptions{
				Source:             source,
				SavePath:           strArg(args, "save_path"),
				Category:           strArg(args, "category"),
				Tags:               strSliceArg(args, "tags"),
				Paused:             boolArg(args, "paused", false),
				Sequential:         boolArg(args, "sequential", false),
				FirstLastPiecePrio: boolArg(args, "first_last_prio", false),
				SkipChecking:       boolArg(args, "skip_checking", false),
				DownloadLimit:      int64(intArg(args, "download_limit", 0)),
				UploadLimit:        int64(intArg(args, "upload_limit", 0)),
				RatioLimit:         floatArg(args, "ratio_limit", 0),
				SeedingTimeLimit:   int64(intArg(args, "seeding_time_limit", 0)),
				Rename:             strArg(args, "rename"),
				AllowPrivateNative: boolArg(args, "allow_private_native", false),
			}
			return s.mgr.AddTorrentSmart(ctx, strArg(args, "profile"), opts)
		},
	})

	// 6. bit_control_torrents
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_control_torrents",
		Description: "Batch control torrent lifecycle, queue order, and flags: start, stop, recheck, reannounce, queue_top, queue_up, queue_down, queue_bottom, set_flags.",
		InputSchema: objSchemaReq(map[string]any{
			"action":          strProp("Action: start, stop, recheck, reannounce, queue_top, queue_up, queue_down, queue_bottom, set_flags"),
			"hashes":          arrStrProp("Torrent infohashes (or ['all'])"),
			"profile":         strProp("Profile name (optional)"),
			"sequential":      boolProp("For set_flags: toggle sequential download"),
			"first_last_prio": boolProp("For set_flags: toggle first/last piece priority"),
			"force_start":     boolProp("For set_flags: toggle force start"),
			"super_seeding":   boolProp("For set_flags: toggle super seeding"),
			"auto_tmm":        boolProp("For set_flags: toggle Auto-TMM"),
		}, []string{"action", "hashes"}),
		Annotations: ToolAnnotations{Title: "Control Torrents", IdempotentHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			b, err := s.mgr.Backend(strArg(args, "profile"))
			if err != nil {
				return nil, err
			}
			hashes := strSliceArg(args, "hashes")
			action := strings.ToLower(strArg(args, "action"))
			switch action {
			case "start", "resume":
				err = b.StartTorrents(ctx, hashes)
			case "stop", "pause":
				err = b.StopTorrents(ctx, hashes)
			case "recheck", "verify":
				err = b.RecheckTorrents(ctx, hashes)
			case "reannounce":
				err = b.ReannounceTorrents(ctx, hashes)
			case "queue_top":
				err = b.SetQueuePriority(ctx, hashes, core.QueueTop)
			case "queue_up":
				err = b.SetQueuePriority(ctx, hashes, core.QueueUp)
			case "queue_down":
				err = b.SetQueuePriority(ctx, hashes, core.QueueDown)
			case "queue_bottom":
				err = b.SetQueuePriority(ctx, hashes, core.QueueBottom)
			case "set_flags":
				var flags core.FlagOptions
				if v, ok := optBoolArg(args, "sequential"); ok {
					flags.Sequential = &v
				}
				if v, ok := optBoolArg(args, "first_last_prio"); ok {
					flags.FirstLastPrio = &v
				}
				if v, ok := optBoolArg(args, "force_start"); ok {
					flags.ForceStart = &v
				}
				if v, ok := optBoolArg(args, "super_seeding"); ok {
					flags.SuperSeeding = &v
				}
				if v, ok := optBoolArg(args, "auto_tmm"); ok {
					flags.AutoTMM = &v
				}
				err = b.SetTorrentFlags(ctx, hashes, flags)
			default:
				return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown control action: " + action}
			}
			if err != nil {
				return nil, err
			}
			return map[string]any{"ok": true, "action": action, "count": len(hashes)}, nil
		},
	})

	// 7. bit_remove_torrents
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_remove_torrents",
		Description: "Remove torrents with optional local file deletion. Supports dry_run preview and enforces confirmation before deleting files or H&R/protected torrents.",
		InputSchema: objSchemaReq(map[string]any{
			"hashes":       arrStrProp("Torrent infohashes to remove"),
			"profile":      strProp("Profile name (optional)"),
			"delete_files": boolProp("Also permanently delete downloaded data on disk"),
			"dry_run":      boolProp("Preview targets and H&R/protected-tag warnings without deleting"),
			"confirm":      boolProp("Explicit confirmation required when delete_files=true or targets carry protected tags"),
		}, []string{"hashes"}),
		Annotations: ToolAnnotations{Title: "Remove Torrents", DestructiveHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			prof := strArg(args, "profile")
			hashes := strSliceArg(args, "hashes")
			deleteFiles := boolArg(args, "delete_files", false)
			dryRun := boolArg(args, "dry_run", false)
			confirm := boolArg(args, "confirm", false)

			preview, err := s.mgr.PreviewDelete(ctx, prof, hashes, deleteFiles)
			if err != nil {
				return nil, err
			}
			if dryRun {
				return map[string]any{"dry_run": true, "preview": preview}, nil
			}
			needsConfirm := (deleteFiles && s.mgr.Config().Safety.RequireDeleteConfirm) || len(preview.Protected) > 0
			if needsConfirm && !confirm {
				return map[string]any{
					"blocked": true,
					"error":   core.NewConfirmationRequiredError("remove_torrents").Error(),
					"preview": preview,
				}, nil
			}
			b, err := s.mgr.Backend(prof)
			if err != nil {
				return nil, err
			}
			if err := b.RemoveTorrents(ctx, hashes, deleteFiles); err != nil {
				return nil, err
			}
			return map[string]any{"ok": true, "removed": len(hashes), "delete_files": deleteFiles}, nil
		},
	})

	// 8. bit_manage_files
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_manage_files",
		Description: "Manage torrent files and paths: set_priority (0=skip, 1=normal, 6=high, 7=max), move_location, rename_torrent, rename_file.",
		InputSchema: objSchemaReq(map[string]any{
			"action":       strProp("Action: set_priority, move_location, rename_torrent, rename_file"),
			"hash":         strProp("Target torrent hash"),
			"hashes":       arrStrProp("Target hashes (for move_location)"),
			"profile":      strProp("Profile name (optional)"),
			"file_indices": arrIntProp("File indices for set_priority"),
			"priority":     intProp("Priority: 0=skip, 1=normal, 6=high, 7=max"),
			"location":     strProp("New save directory for move_location"),
			"name":         strProp("New torrent name for rename_torrent"),
			"old_path":     strProp("Old file path for rename_file"),
			"new_path":     strProp("New file path for rename_file"),
		}, []string{"action"}),
		Annotations: ToolAnnotations{Title: "Manage Torrent Files"},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			b, err := s.mgr.Backend(strArg(args, "profile"))
			if err != nil {
				return nil, err
			}
			action := strings.ToLower(strArg(args, "action"))
			switch action {
			case "set_priority":
				err = b.SetFilePriority(ctx, strArg(args, "hash"), intSliceArg(args, "file_indices"), core.FilePriority(intArg(args, "priority", 1)))
			case "move_location":
				hashes := strSliceArg(args, "hashes")
				if len(hashes) == 0 && strArg(args, "hash") != "" {
					hashes = []string{strArg(args, "hash")}
				}
				err = b.SetLocation(ctx, hashes, strArg(args, "location"))
			case "rename_torrent":
				err = b.RenameTorrent(ctx, strArg(args, "hash"), strArg(args, "name"))
			case "rename_file":
				err = b.RenameFile(ctx, strArg(args, "hash"), strArg(args, "old_path"), strArg(args, "new_path"))
			default:
				return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown file action: " + action}
			}
			if err != nil {
				return nil, err
			}
			return map[string]any{"ok": true, "action": action}, nil
		},
	})

	// 9. bit_manage_taxonomy
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_manage_taxonomy",
		Description: "Manage torrent categories and tags: list_categories, create_category, edit_category, remove_categories, set_category, list_tags, create_tags, delete_tags, add_tags, remove_tags.",
		InputSchema: objSchemaReq(map[string]any{
			"action":    strProp("Operation to execute"),
			"profile":   strProp("Profile name (optional)"),
			"name":      strProp("Category name"),
			"save_path": strProp("Category save path"),
			"names":     arrStrProp("Category names to remove"),
			"tags":      arrStrProp("Tags to create, delete, add, or remove"),
			"hashes":    arrStrProp("Target torrent hashes"),
		}, []string{"action"}),
		Annotations: ToolAnnotations{Title: "Categories & Tags", IdempotentHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			b, err := s.mgr.Backend(strArg(args, "profile"))
			if err != nil {
				return nil, err
			}
			switch strings.ToLower(strArg(args, "action")) {
			case "list_categories":
				return b.ListCategories(ctx)
			case "create_category":
				return okResp(b.CreateCategory(ctx, strArg(args, "name"), strArg(args, "save_path")))
			case "edit_category":
				return okResp(b.EditCategory(ctx, strArg(args, "name"), strArg(args, "save_path")))
			case "remove_categories":
				return okResp(b.RemoveCategories(ctx, strSliceArg(args, "names")))
			case "set_category":
				return okResp(b.SetCategory(ctx, strSliceArg(args, "hashes"), strArg(args, "name")))
			case "list_tags":
				return b.ListTags(ctx)
			case "create_tags":
				return okResp(b.CreateTags(ctx, strSliceArg(args, "tags")))
			case "delete_tags":
				return okResp(b.DeleteTags(ctx, strSliceArg(args, "tags")))
			case "add_tags":
				return okResp(b.AddTags(ctx, strSliceArg(args, "hashes"), strSliceArg(args, "tags")))
			case "remove_tags":
				return okResp(b.RemoveTags(ctx, strSliceArg(args, "hashes"), strSliceArg(args, "tags")))
			default:
				return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown taxonomy action"}
			}
		},
	})

	// 10. bit_manage_limits_and_prefs
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_manage_limits_and_prefs",
		Description: "Configure bandwidth limits, alt-speed mode, per-torrent share limits, trackers, peer bans, preferences, and logs.",
		InputSchema: objSchemaReq(map[string]any{
			"action":             strProp("Action: set_global_limits, toggle_alt_speed, set_torrent_limits, add_trackers, remove_trackers, ban_peers, get_preferences, set_preferences, get_logs"),
			"profile":            strProp("Profile name (optional)"),
			"hashes":             arrStrProp("Target torrent hashes"),
			"hash":               strProp("Single torrent hash (for trackers)"),
			"download_limit":     intProp("Download speed limit in bytes/sec (0 = unlimited)"),
			"upload_limit":       intProp("Upload speed limit in bytes/sec (0 = unlimited)"),
			"ratio_limit":        numProp("Per-torrent share ratio limit"),
			"seeding_time_limit": intProp("Per-torrent seeding time limit in minutes"),
			"urls":               arrStrProp("Tracker URLs"),
			"peers":              arrStrProp("Peers to ban (ip:port)"),
			"preferences":        map[string]any{"type": "object", "description": "Preferences map for set_preferences"},
			"limit":              intProp("Max log entries for get_logs"),
		}, []string{"action"}),
		Annotations: ToolAnnotations{Title: "Limits, Trackers & Preferences"},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			b, err := s.mgr.Backend(strArg(args, "profile"))
			if err != nil {
				return nil, err
			}
			switch strings.ToLower(strArg(args, "action")) {
			case "set_global_limits":
				var gl core.GlobalLimitOptions
				if v, ok := optInt64Arg(args, "download_limit"); ok {
					gl.DownloadLimit = &v
				}
				if v, ok := optInt64Arg(args, "upload_limit"); ok {
					gl.UploadLimit = &v
				}
				return okResp(b.SetGlobalLimits(ctx, gl))
			case "toggle_alt_speed":
				enabled, err := b.ToggleAltSpeed(ctx)
				if err != nil {
					return nil, err
				}
				return map[string]any{"alt_speed_enabled": enabled}, nil
			case "set_torrent_limits":
				var tl core.LimitOptions
				if v, ok := optInt64Arg(args, "download_limit"); ok {
					tl.DownloadLimit = &v
				}
				if v, ok := optInt64Arg(args, "upload_limit"); ok {
					tl.UploadLimit = &v
				}
				if v, ok := optFloatArg(args, "ratio_limit"); ok {
					tl.RatioLimit = &v
				}
				if v, ok := optInt64Arg(args, "seeding_time_limit"); ok {
					tl.SeedingTimeLimit = &v
				}
				return okResp(b.SetTorrentLimits(ctx, strSliceArg(args, "hashes"), tl))
			case "add_trackers":
				return okResp(b.AddTrackers(ctx, strArg(args, "hash"), strSliceArg(args, "urls")))
			case "remove_trackers":
				return okResp(b.RemoveTrackers(ctx, strArg(args, "hash"), strSliceArg(args, "urls")))
			case "ban_peers":
				return okResp(b.BanPeers(ctx, strSliceArg(args, "peers")))
			case "get_preferences":
				return b.GetPreferences(ctx)
			case "set_preferences":
				prefs, _ := args["preferences"].(map[string]any)
				return okResp(b.SetPreferences(ctx, prefs))
			case "get_logs":
				return b.GetLogs(ctx, intArg(args, "limit", 50))
			default:
				return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown action"}
			}
		},
	})

	// 11. bit_search
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_search",
		Description: "Search across configured Torznab/Prowlarr/public indexers and qBittorrent plugins. Parses resolution/BDMV/REMUX/HDR/audio, ranks results, redacts secrets, and returns opaque search_result_id handles for safe enqueueing via bit_add_torrent.",
		InputSchema: objSchemaReq(map[string]any{
			"query":             strProp("Search keywords"),
			"category":          strProp("Optional category filter"),
			"indexers":          arrStrProp("Optional subset of indexer names"),
			"prefer_resolution": strProp("Preferred resolution for ranking: 2160p, 1080p, 720p"),
			"prefer_source":     strProp("Preferred source: BDMV, BD-ISO, REMUX, BluRay, WEB-DL"),
			"prefer_codec":      strProp("Preferred video codec: HEVC, AV1, AVC"),
			"freeleech_only":    boolProp("Only return freeleech hits"),
			"min_seeders":       intProp("Minimum seeders"),
			"limit":             intProp("Max ranked results (default 15)"),
			"include_qb_search": boolProp("Also query qBittorrent search plugins if a qB profile is configured"),
		}, []string{"query"}),
		Annotations: ToolAnnotations{Title: "Search Torrents", ReadOnlyHint: true, OpenWorldHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			var remotes []core.RemoteSearchBackend
			if boolArg(args, "include_qb_search", false) {
				for _, name := range s.mgr.ProfileNames() {
					if b, err := s.mgr.Backend(name); err == nil {
						if rsb, ok := b.(core.RemoteSearchBackend); ok {
							remotes = append(remotes, rsb)
						}
					}
				}
			}
			agg := search.NewAggregator(s.mgr.Config().Indexers, remotes...)
			resp, err := agg.Search(ctx, search.QueryOptions{
				Query:            strArg(args, "query"),
				Category:         strArg(args, "category"),
				Indexers:         strSliceArg(args, "indexers"),
				PreferResolution: strArg(args, "prefer_resolution"),
				PreferSource:     strArg(args, "prefer_source"),
				PreferCodec:      strArg(args, "prefer_codec"),
				FreeleechOnly:    boolArg(args, "freeleech_only", false),
				FreeleechBonus:   true,
				MinSeeders:       intArg(args, "min_seeders", 0),
				Limit:            intArg(args, "limit", 15),
				RedactSecrets:    false, // Redact after caching raw URL behind opaque result_id.
			})
			if err != nil {
				return nil, err
			}

			type annotatedHit struct {
				ResultID string `json:"search_result_id"`
				core.SearchResult
			}
			hits := make([]annotatedHit, 0, len(resp.Results))
			for _, r := range resp.Results {
				rawSource := r.MagnetURI
				if rawSource == "" {
					rawSource = r.DownloadURL
				}
				rid := s.cacheSearchHit(cachedSearchHit{
					Title:     r.Title,
					SourceURL: rawSource,
					Private:   r.Private,
					Indexer:   r.Indexer,
					CreatedAt: time.Now(),
				})
				r.MagnetURI = core.RedactMagnet(r.MagnetURI)
				r.DownloadURL = core.RedactURL(r.DownloadURL)
				r.DetailsURL = core.RedactURL(r.DetailsURL)
				hits = append(hits, annotatedHit{ResultID: rid, SearchResult: r})
			}
			return map[string]any{
				"query":   resp.Query,
				"total":   resp.Total,
				"results": hits,
				"errors":  resp.Errors,
			}, nil
		},
	})

	// 12. bit_manage_rss
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_manage_rss",
		Description: "Manage local or qBittorrent RSS feeds and auto-download rules: list, fetch_feed, run_rules (supports dry_run), list_remote, add_remote_feed, set_remote_rule.",
		InputSchema: objSchemaReq(map[string]any{
			"action":    strProp("Action: list, fetch_feed, run_rules, list_remote, add_remote_feed, remove_remote_feed, set_remote_rule, remove_remote_rule"),
			"profile":   strProp("Profile for remote qBittorrent RSS operations"),
			"feed_name": strProp("Feed name for fetch_feed"),
			"feed_url":  strProp("Feed URL for add_remote_feed"),
			"feed_path": strProp("Feed path/name in qBittorrent"),
			"rule_name": strProp("Rule name"),
			"dry_run":   boolProp("Preview rule matches without enqueueing (default true for run_rules)"),
		}, []string{"action"}),
		Annotations: ToolAnnotations{Title: "RSS Feeds & Auto-DL Rules"},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			cfg := s.mgr.Config()
			action := strings.ToLower(strArg(args, "action"))
			switch action {
			case "list":
				feeds := make([]core.RSSFeed, len(cfg.RSSFeeds))
				for i, f := range cfg.RSSFeeds {
					f.URL = core.RedactURL(f.URL)
					feeds[i] = f
				}
				return map[string]any{"feeds": feeds, "rules": cfg.RSSRules}, nil
			case "fetch_feed":
				name := strArg(args, "feed_name")
				rssMgr := rss.NewManager(filepath.Join(cfg.Daemon.StateDir, "rss_history.json"))
				for _, f := range cfg.RSSFeeds {
					if strings.EqualFold(f.Name, name) {
						items, err := rssMgr.FetchFeed(ctx, f)
						if err != nil {
							return nil, err
						}
						for i := range items {
							items[i].Link = core.RedactURL(items[i].Link)
							items[i].TorrentURL = core.RedactURL(items[i].TorrentURL)
						}
						return items, nil
					}
				}
				return nil, core.NewNotFoundError("rss_feed", name)
			case "run_rules":
				dryRun := boolArg(args, "dry_run", true)
				rssMgr := rss.NewManager(filepath.Join(cfg.Daemon.StateDir, "rss_history.json"))
				return rssMgr.RunRules(ctx, cfg.RSSFeeds, cfg.RSSRules, dryRun, func(ctx context.Context, rule core.RSSRule, item core.RSSItem) error {
					src := item.MagnetURI
					if src == "" {
						src = item.TorrentURL
					}
					_, err := s.mgr.AddTorrentSmart(ctx, rule.TargetProfile, core.AddOptions{
						Source:   src,
						Category: rule.AssignedCategory,
						Tags:     rule.Tags,
						SavePath: rule.SavePath,
						Paused:   rule.AddPaused,
					})
					return err
				})
			case "list_remote":
				b, err := s.mgr.Backend(strArg(args, "profile"))
				if err != nil {
					return nil, err
				}
				rb, ok := b.(core.RemoteRSSBackend)
				if !ok {
					return nil, core.NewUnsupportedError(b.Kind(), "RemoteRSS")
				}
				feeds, err := rb.ListRemoteRSSFeeds(ctx)
				if err != nil {
					return nil, err
				}
				rules, err := rb.ListRemoteRSSRules(ctx)
				if err != nil {
					return nil, err
				}
				return map[string]any{"feeds": feeds, "rules": rules}, nil
			case "add_remote_feed":
				b, err := s.mgr.Backend(strArg(args, "profile"))
				if err != nil {
					return nil, err
				}
				rb, ok := b.(core.RemoteRSSBackend)
				if !ok {
					return nil, core.NewUnsupportedError(b.Kind(), "AddRemoteRSSFeed")
				}
				return okResp(rb.AddRemoteRSSFeed(ctx, strArg(args, "feed_url"), strArg(args, "feed_path")))
			case "remove_remote_feed":
				b, err := s.mgr.Backend(strArg(args, "profile"))
				if err != nil {
					return nil, err
				}
				rb, ok := b.(core.RemoteRSSBackend)
				if !ok {
					return nil, core.NewUnsupportedError(b.Kind(), "RemoveRemoteRSSFeed")
				}
				return okResp(rb.RemoveRemoteRSSFeed(ctx, strArg(args, "feed_path")))
			default:
				return nil, &core.AppError{Code: core.ErrCodeInvalidInput, Message: "unknown rss action: " + action}
			}
		},
	})

	// 13. bit_inspect_or_audit_meta
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_inspect_or_audit_meta",
		Description: "Inspect a .torrent file or magnet URI, or run a PT/BD compliance audit on a .torrent file or release directory (checks BEP 27 private flag, piece size ladder, BDMV/CERTIFICATE structure, junk files, and embedded passkeys).",
		InputSchema: objSchemaReq(map[string]any{
			"target": strProp("Path to .torrent file, release directory, or magnet URI"),
			"audit":  boolProp("Run full PT & Blu-ray compliance audit (default true)"),
		}, []string{"target"}),
		Annotations: ToolAnnotations{Title: "Inspect & Audit Torrent Metadata", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			target := strArg(args, "target")
			if strings.HasPrefix(strings.ToLower(strings.TrimSpace(target)), "magnet:?") {
				m, err := torrentmeta.ParseMagnet(target)
				if err != nil {
					return nil, err
				}
				return torrentmeta.RedactMeta(m), nil
			}
			st, err := os.Stat(target)
			if err != nil {
				return nil, err
			}
			if st.IsDir() {
				return torrentmeta.AuditDirectory(target)
			}
			if boolArg(args, "audit", true) {
				return torrentmeta.AuditTorrentFile(target)
			}
			m, err := torrentmeta.InspectFile(target)
			if err != nil {
				return nil, err
			}
			return torrentmeta.RedactMeta(m), nil
		},
	})

	// 14. bit_create_torrent
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_create_torrent",
		Description: "Create a PT/BD-compliant .torrent file from a local file or directory, automatically choosing an optimal piece size and stripping OS junk files.",
		InputSchema: objSchemaReq(map[string]any{
			"input_path":   strProp("File or directory path to pack"),
			"output_path":  strProp("Destination .torrent file path"),
			"trackers":     arrStrProp("Tracker announce URLs"),
			"private":      boolProp("Set BEP 27 private=1 flag (required for PT)"),
			"source":       strProp("Optional info.source tracker tag for unique cross-seed infohash"),
			"comment":      strProp("Optional torrent comment"),
			"piece_length": intProp("Optional explicit piece size in bytes (power of two); 0 = auto PT/BD ladder"),
		}, []string{"input_path", "output_path"}),
		Annotations: ToolAnnotations{Title: "Create Torrent"},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			raw, meta, err := torrentmeta.CreateTorrent(torrentmeta.CreateOptions{
				InputPath:   strArg(args, "input_path"),
				Trackers:    strSliceArg(args, "trackers"),
				Private:     boolArg(args, "private", false),
				Source:      strArg(args, "source"),
				Comment:     strArg(args, "comment"),
				PieceLength: int64(intArg(args, "piece_length", 0)),
			})
			if err != nil {
				return nil, err
			}
			outPath := strArg(args, "output_path")
			if err := os.MkdirAll(filepath.Dir(outPath), 0o755); err != nil {
				return nil, err
			}
			if err := os.WriteFile(outPath, raw, 0o600); err != nil {
				return nil, err
			}
			return map[string]any{
				"output_path": outPath,
				"meta":        torrentmeta.RedactMeta(meta),
			}, nil
		},
	})

	// 15. bit_plan_cross_seed
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_plan_cross_seed",
		Description: "Evaluate torrents for safe hardlink cross-seeding across private trackers (blocks incomplete downloads to prevent piece-boundary corruption).",
		InputSchema: objSchema(map[string]any{
			"profile": strProp("Profile name or 'all'"),
		}),
		Annotations: ToolAnnotations{Title: "Plan Safe Cross-Seed", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			return s.mgr.PlanCrossSeed(ctx, strArg(args, "profile"))
		},
	})

	// 16. bit_pt_whitelist
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_pt_whitelist",
		Description: "Query the built-in PT/BD client compliance database (PeerID prefixes, User-Agent conventions, banned vs whitelisted clients, and libtorrent tuning advice).",
		InputSchema: objSchema(map[string]any{
			"query": strProp("Optional client name or tier filter (e.g. qbittorrent, banned, whitelisted)"),
		}),
		Annotations: ToolAnnotations{Title: "PT Client Whitelist Guide", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			return ptguard.LookupClient(strArg(args, "query")), nil
		},
	})

	// 17. bit_wait_progress
	s.proto.RegisterTool(ToolDefinition{
		Name:        "bit_wait_progress",
		Description: "Wait efficiently for a torrent to reach target_progress (default 1.0) up to timeout_sec (max 60s), avoiding high-frequency LLM polling loops.",
		InputSchema: objSchemaReq(map[string]any{
			"hash":            strProp("Torrent infohash"),
			"profile":         strProp("Profile name (optional)"),
			"target_progress": numProp("Target progress 0.0-1.0 (default 1.0)"),
			"timeout_sec":     intProp("Max wait duration in seconds (default 20, max 60)"),
		}, []string{"hash"}),
		Annotations: ToolAnnotations{Title: "Wait For Progress", ReadOnlyHint: true},
		Handler: func(ctx context.Context, args map[string]any) (any, error) {
			b, err := s.mgr.Backend(strArg(args, "profile"))
			if err != nil {
				return nil, err
			}
			hash := strArg(args, "hash")
			target := floatArg(args, "target_progress", 1.0)
			timeout := intArg(args, "timeout_sec", 20)
			if timeout <= 0 || timeout > 60 {
				timeout = 20
			}
			deadline := time.Now().Add(time.Duration(timeout) * time.Second)
			for {
				t, err := b.GetTorrent(ctx, hash)
				if err != nil {
					return nil, err
				}
				if t.Progress >= target || t.State == core.StateError {
					return map[string]any{"reached": t.Progress >= target, "torrent": t.Compact()}, nil
				}
				if time.Now().After(deadline) {
					return map[string]any{"reached": false, "timed_out": true, "torrent": t.Compact()}, nil
				}
				select {
				case <-ctx.Done():
					return nil, ctx.Err()
				case <-time.After(1 * time.Second):
				}
			}
		},
	})
}

func (s *Server) registerResources() {
	s.proto.RegisterResource(ResourceDefinition{
		URI:         "torrent://status",
		Name:        "Global Transfer Status",
		Description: "Aggregated transfer stats and profile health across configured backends.",
		MimeType:    "application/json",
		Read: func(ctx context.Context) (string, error) {
			b, err := json.MarshalIndent(s.mgr.Doctor(ctx), "", "  ")
			return string(b), err
		},
	})
	s.proto.RegisterResource(ResourceDefinition{
		URI:         "torrent://profiles",
		Name:        "Configured Profiles & Routing",
		Description: "Configured BitTorrent backends, PT whitelist flags, and routing rules (secrets omitted).",
		MimeType:    "application/json",
		Read: func(ctx context.Context) (string, error) {
			cfg := s.mgr.Config()
			b, err := json.MarshalIndent(map[string]any{
				"default_profile": cfg.DefaultProfile,
				"profiles":        cfg.Profiles,
				"routing_rules":   cfg.RoutingRules,
			}, "", "  ")
			return string(b), err
		},
	})
	s.proto.RegisterResource(ResourceDefinition{
		URI:         "torrent://torrents",
		Name:        "Active Torrents Summary",
		Description: "Compact summary list of torrents across all profiles.",
		MimeType:    "application/json",
		Read: func(ctx context.Context) (string, error) {
			items, errs, err := s.mgr.ListTorrents(ctx, "all", core.ListFilter{Limit: 100})
			if err != nil {
				return "", err
			}
			compact := make([]core.TorrentCompact, len(items))
			for i, it := range items {
				compact[i] = it.Compact()
			}
			b, err := json.MarshalIndent(map[string]any{"torrents": compact, "errors": errs}, "", "  ")
			return string(b), err
		},
	})
	s.proto.RegisterResource(ResourceDefinition{
		URI:         "torrent://whitelist",
		Name:        "PT Client Whitelist Reference",
		Description: "Curated PT/BD client compliance reference database.",
		MimeType:    "application/json",
		Read: func(ctx context.Context) (string, error) {
			b, err := json.MarshalIndent(ptguard.WhitelistDatabase(), "", "  ")
			return string(b), err
		},
	})
}

func (s *Server) registerPrompts() {
	s.proto.RegisterPrompt(PromptDefinition{
		Name:        "find-and-download",
		Description: "Search indexers, compare release quality/BDMV/freeleech/seeders, and enqueue on the safest profile.",
		Arguments: []PromptArgument{
			{Name: "query", Description: "Media or dataset query", Required: true},
			{Name: "prefer_quality", Description: "Optional quality target (e.g. 2160p REMUX or BDMV)"},
		},
		Render: func(args map[string]string) ([]map[string]any, error) {
			msg := fmt.Sprintf("Search for %q using bit_search (preferred quality: %q). Summarize top 5 candidates with resolution, source, HDR/audio, size, seeders, and freeleech status. After I pick one (or if clearly optimal), enqueue via bit_add_torrent using its search_result_id and confirm routing.", args["query"], args["prefer_quality"])
			return []map[string]any{{"role": "user", "content": map[string]any{"type": "text", "text": msg}}}, nil
		},
	})
	s.proto.RegisterPrompt(PromptDefinition{
		Name:        "audit-pt-release",
		Description: "Audit a .torrent file or BDMV release directory against PT/BD tracker rules before uploading or seeding.",
		Arguments: []PromptArgument{
			{Name: "path", Description: "Path to .torrent or release directory", Required: true},
		},
		Render: func(args map[string]string) ([]map[string]any, error) {
			msg := fmt.Sprintf("Run bit_inspect_or_audit_meta on %q, report all PT/BD compliance findings (private flag, piece size, BDMV/CERTIFICATE integrity, junk files), and suggest exact remediation steps.", args["path"])
			return []map[string]any{{"role": "user", "content": map[string]any{"type": "text", "text": msg}}}, nil
		},
	})
	s.proto.RegisterPrompt(PromptDefinition{
		Name:        "triage-stalled-torrents",
		Description: "Diagnose stalled or errored torrents across all configured profiles.",
		Render: func(args map[string]string) ([]map[string]any, error) {
			msg := "Use bit_list_torrents(profile='all') to identify stalled or errored torrents, inspect their trackers and peers with bit_inspect_torrent, and recommend targeted fixes (reannounce, recheck, speed limits, or tracker cleanup)."
			return []map[string]any{{"role": "user", "content": map[string]any{"type": "text", "text": msg}}}, nil
		},
	})
	s.proto.RegisterPrompt(PromptDefinition{
		Name:        "safe-ratio-cleanup",
		Description: "Identify completed torrents eligible for cleanup while protecting H&R and permanent seeding tasks.",
		Render: func(args map[string]string) ([]map[string]any, error) {
			msg := "List completed torrents across profiles, highlight low-ratio or H&R-tagged items to preserve, and preview candidate deletions with bit_remove_torrents(dry_run=true) before asking for confirmation."
			return []map[string]any{{"role": "user", "content": map[string]any{"type": "text", "text": msg}}}, nil
		},
	})
}

func (s *Server) cacheSearchHit(hit cachedSearchHit) string {
	s.cacheMu.Lock()
	defer s.cacheMu.Unlock()
	// Prune entries older than 30 minutes to bound memory.
	cutoff := time.Now().Add(-30 * time.Minute)
	for k, v := range s.searchCache {
		if v.CreatedAt.Before(cutoff) {
			delete(s.searchCache, k)
		}
	}
	s.nextHitID++
	id := fmt.Sprintf("sr_%d", s.nextHitID)
	s.searchCache[id] = hit
	return id
}

func (s *Server) lookupSearchHit(id string) (cachedSearchHit, bool) {
	s.cacheMu.Lock()
	defer s.cacheMu.Unlock()
	h, ok := s.searchCache[id]
	return h, ok
}

func summarizePieces(states []int) map[string]int {
	var missing, downloading, complete int
	for _, st := range states {
		switch st {
		case 2:
			complete++
		case 1:
			downloading++
		default:
			missing++
		}
	}
	return map[string]int{
		"total":       len(states),
		"complete":    complete,
		"downloading": downloading,
		"missing":     missing,
	}
}

func okResp(err error) (any, error) {
	if err != nil {
		return nil, err
	}
	return map[string]any{"ok": true}, nil
}

func objSchema(props map[string]any) map[string]any {
	return map[string]any{"type": "object", "properties": props}
}

func objSchemaReq(props map[string]any, req []string) map[string]any {
	return map[string]any{"type": "object", "properties": props, "required": req}
}

func strProp(desc string) map[string]any {
	return map[string]any{"type": "string", "description": desc}
}
func intProp(desc string) map[string]any {
	return map[string]any{"type": "integer", "description": desc}
}
func numProp(desc string) map[string]any {
	return map[string]any{"type": "number", "description": desc}
}
func boolProp(desc string) map[string]any {
	return map[string]any{"type": "boolean", "description": desc}
}
func arrStrProp(desc string) map[string]any {
	return map[string]any{"type": "array", "items": map[string]any{"type": "string"}, "description": desc}
}
func arrIntProp(desc string) map[string]any {
	return map[string]any{"type": "array", "items": map[string]any{"type": "integer"}, "description": desc}
}

func strArg(m map[string]any, k string) string {
	v, _ := m[k].(string)
	return strings.TrimSpace(v)
}

func boolArg(m map[string]any, k string, def bool) bool {
	if v, ok := m[k].(bool); ok {
		return v
	}
	return def
}

func optBoolArg(m map[string]any, k string) (bool, bool) {
	v, ok := m[k].(bool)
	return v, ok
}

func intArg(m map[string]any, k string, def int) int {
	if v, ok := m[k].(float64); ok {
		return int(v)
	}
	return def
}

func optInt64Arg(m map[string]any, k string) (int64, bool) {
	v, ok := m[k].(float64)
	return int64(v), ok
}

func floatArg(m map[string]any, k string, def float64) float64 {
	if v, ok := m[k].(float64); ok {
		return v
	}
	return def
}

func optFloatArg(m map[string]any, k string) (float64, bool) {
	v, ok := m[k].(float64)
	return v, ok
}

func strSliceArg(m map[string]any, k string) []string {
	raw, ok := m[k].([]any)
	if !ok {
		return nil
	}
	out := make([]string, 0, len(raw))
	for _, it := range raw {
		if s, ok := it.(string); ok && strings.TrimSpace(s) != "" {
			out = append(out, strings.TrimSpace(s))
		}
	}
	return out
}

func intSliceArg(m map[string]any, k string) []int {
	raw, ok := m[k].([]any)
	if !ok {
		return nil
	}
	out := make([]int, 0, len(raw))
	for _, it := range raw {
		if f, ok := it.(float64); ok {
			out = append(out, int(f))
		}
	}
	return out
}
