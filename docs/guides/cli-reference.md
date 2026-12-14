# CLI Reference

Global flags work on every subcommand:

| Flag | Description |
| --- | --- |
| `--config <path>` | Config YAML path (defaults to `$BIT_CONFIG` or `~/.config/bit/config.yaml`) |
| `-p, --profile <name>` | Target backend profile (use `all` on `list`/`status` to aggregate) |
| `--json` | Pretty-printed JSON output |
| `--jsonl` | Newline-delimited JSON output (ideal for pipes and streaming) |
| `--fields <a,b,c>` | Keep only selected fields in JSON/JSONL output to reduce LLM tokens |
| `--compact` | Emit compact summaries for `list` |
| `-q, --quiet` | Emit hashes/IDs only |

## Exit Codes

- `0`: Success
- `1`: General or backend error
- `3`: Resource not found
- `4`: Blocked by BEP 27 PT whitelist guard
- `5`: Destructive operation requires `--confirm`
- `6`: Authentication failed
- `7`: Local `bit daemon` unreachable

## Key Commands

```bash
# Start built-in BitTorrent engine + HTTP Range streamer (+ optional MCP HTTP)
bit daemon
bit daemon --with-mcp --mcp-addr 127.0.0.1:19091

# Check profiles & health
bit profiles
bit doctor
bit status
bit whitelist qbittorrent

# Search & rank across Prowlarr/Torznab/public indexers (+ optional qB plugins)
bit search "Ubuntu 24.04" --min-seeders 5
bit search "Dune 2024" --prefer-res 2160p --prefer-source REMUX --freeleech --add-top

# Add, list, inspect, stream, and watch progress
bit add "magnet:?xt=urn:btih:..." --category iso --sequential
bit list --all-profiles --compact --json --fields hash,name,state,progress_pct,dl_speed
bit get <hash> --files --trackers --peers --pieces --stream-url
bit stream <hash> --file 0
bit watch <hash> --jsonl --until-complete

# Full qBittorrent-aligned controls
bit start <hash...>
bit stop <hash...>
bit recheck <hash...>
bit reannounce <hash...>
bit file-prio <hash> --indices 0,2 --priority skip
bit queue top <hash>
bit limit <hash> --dl 5242880 --up 2097152 --ratio 2.0 --seed-time 1440
bit toggle <hash> --sequential --first-last --super-seeding
bit move <hash> --to /mnt/storage/movies
bit rename <hash> --name "New Display Name"
bit categories create movies --save-path /data/movies
bit tags add pt,hr <hash>
bit speed set --dl 20971520 --up 10485760
bit speed alt-toggle
bit prefs get
bit logs --limit 50

# Safe deletion with H&R / protected-tag preview
bit remove <hash> --delete-files --dry-run
bit remove <hash> --delete-files --confirm

# Offline .torrent inspection, PT/BD compliance audit, creation, and cross-seed planning
bit meta inspect release.torrent
bit meta audit /path/to/Movie.2160p.UHD.BDMV
bit meta create /path/to/Movie.2160p.UHD.BDMV -o release.torrent --private --source TRACKER --tracker https://pt.example.org/announce
bit cross-seed plan

# RSS automation
bit rss list
bit rss run --dry-run
bit rss run --dry-run=false
```
