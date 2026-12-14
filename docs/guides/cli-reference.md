# CLI Reference

`bit` supports both **minimal daily ergonomics** (`ls`, `add`, `get`, `start`, `stop`, `rm`, `find`, `watch`, `serve`, `mcp`, `status`) and **1:1 qBittorrent/mainstream control commands** across all profiles.

## Global Flags

| Flag | Env | Description |
|---|---|---|
| `--config <path>` | `BIT_CONFIG` | Config YAML path (default `~/.config/bit/config.yaml`) |
| `-p, --profile <name>` | `BIT_PROFILE` | Target backend profile (`all` supported by `ls`, `status`, `cross-seed`) |
| `--json` | — | Pretty-printed JSON output |
| `--jsonl` | — | Newline-delimited JSON stream (one object per line) |
| `--fields <a,b,c>` | — | Project selected JSON keys (supports dot notation, implies JSON) |
| `--compact` | — | Minimal context-efficient JSON fields for AI agents |
| `-q, --quiet` | — | Minimal output (hashes only for `ls`/`add`) |

## Semantic Exit Codes

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | General / validation / backend error |
| `3` | Resource or torrent not found (`NOT_FOUND`) |
| `4` | Blocked by BEP 27 PT whitelist guard (`PT_WHITELIST_BLOCKED`) |
| `5` | Destructive action requires `--confirm` (`CONFIRMATION_REQUIRED`) |
| `6` | Authentication failed (`AUTH_FAILED`) |
| `7` | Local `bit serve` daemon unreachable (`DAEMON_UNREACHABLE`) |

## Minimal Daily Commands

```bash
bit serve                                    # Start Rust engine + embedded Web UI + /api/v1 + /api/v2 + /mcp
bit status                                   # Global transfer speeds & profile health
bit ls [--state downloading] [--json]        # List torrents (alias: list)
bit get <hash> [--include all]               # Inspect metadata, files, trackers, peers, pieces, webseeds
bit add <magnet|url|file.torrent> [--paused] # Smart-routed add with BEP 27 PT guard
bit start <hash...>                          # Start / resume (alias: resume)
bit stop <hash...>                           # Stop / pause (alias: pause)
bit rm <hash...> [--delete-files --confirm]  # Safe remove with --dry-run & H&R/protected-tag warnings
bit find "Dune 2024" --prefer-resolution 2160p --freeleech
bit watch <hash> --target 1.0 --jsonl        # Stream live progress until complete or timeout
bit mcp --transport stdio                    # Run MCP server (or --transport http --listen 127.0.0.1:19091)
```

## Full 1:1 Control Commands

```bash
# Maintenance & queue
bit recheck <hash...>
bit reannounce <hash...>
bit queue <top|up|down|bottom> <hash...>

# Files, streaming, export, relocation & rename
bit files <hash>
bit file-prio <hash> <idx1,idx2> <0|1|6|7|skip|normal|high|max>
bit stream <hash> [file_index]               # HTTP 206 Range streaming URL (native/rqbit)
bit export <hash> -o out.torrent
bit move <target_dir> <hash...>
bit rename <hash> "New Display Name"
bit rename-file <hash> old/path.mkv new/path.mkv
bit rename-folder <hash> old_dir new_dir

# Trackers, peers, pieces, webseeds
bit trackers list <hash>
bit trackers add <hash> <url...>
bit trackers edit <hash> <old_url> <new_url>
bit trackers remove <hash> <url...>
bit peers list <hash>
bit peers add <hash> <ip:port...>
bit peers ban <ip:port...>
bit pieces <hash> [--hashes]
bit webseeds <hash>

# Limits, flags, categories, tags, preferences, logs
bit limit <hash...> --dl 2097152 --up 1048576 --ratio 2.0 --seeding-time 10080
bit toggle <hash...> --sequential true --first-last true --auto-tmm true --super-seeding false --force-start false
bit cat list | create <name> [save_path] | edit <name> <save_path> | remove <names...> | set <cat> <hashes...>
bit tag list | create <tags...> | delete <tags...> | add <tag> <hashes...> | remove <tag> <hashes...>
bit speed set --dl 10485760 --up 5242880
bit speed alt-toggle
bit prefs get
bit prefs set '{"max_active_downloads": 5}' --confirm
bit logs [--peers] [--limit 50]

# Search plugins & RSS
bit plugins list | install <urls...> | uninstall <names...> | enable <names...> | disable <names...> | update
bit rss list
bit rss run [--apply]                        # Default dry-run; --apply enqueues matches
bit rss remote-list | remote-add-feed <url> [path] | remote-remove <path> | remote-remove-rule <name>

# PT / BD toolkit & diagnostics
bit meta inspect <file.torrent|magnet>
bit meta create <input> -o <out.torrent> --private --source TAG -t <announce_url>
bit meta audit <file.torrent|release_dir>
bit cross-seed plan
bit profiles
bit doctor
bit whitelist [query]
bit config init [--force]
bit config show
bit version
```
