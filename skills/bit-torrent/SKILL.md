---
name: bit-torrent
description: Search, inspect, audit, download, stream, and manage BitTorrent and Private Tracker (PT/BD) tasks using the `bit` CLI or MCP server. Supports the built-in native engine plus qBittorrent (v4/v5), Transmission, Deluge, rTorrent, rqbit, and aria2 with automatic PT whitelist safety and passkey redaction.
---

# bit — Agent-Native BitTorrent Workflow Skill

Use `bit` via MCP tools (`bit mcp`) when configured, or fall back to structured JSON CLI commands (`bit --json ...`).

## Core Safety Rules
1. **Never bypass PT client whitelists or spoof PeerID/User-Agent.** `bit` automatically blocks `info.private == 1` torrents on non-whitelisted engines (`native`, `rqbit`, `aria2`) and routes them to configured PT-whitelisted profiles (`qbittorrent`, `transmission`, `deluge`, `rtorrent`). Only pass `--allow-private-native` for self-hosted trackers without client whitelists.
2. **Never expose tracker passkeys or API keys.** `bit` redacts passkeys automatically. When adding a hit from `bit_search`, pass its opaque `search_result_id` to `bit_add_torrent` rather than extracting raw secret URLs.
3. **Always preview destructive deletes.** Run `bit remove --dry-run` (or `bit_remove_torrents(dry_run=true)`) before deleting local files or torrents tagged `hr`, `keep`, or `pt-perm`, and require explicit user approval before passing `--confirm` / `confirm=true`.
4. **Never hardlink cross-seed incomplete torrents.** Run `bit cross-seed plan` first; only cross-seed 100% completed torrents, add the target `.torrent` paused, and `recheck` to 100% before starting.

## Common Agent Workflows

### 1. Check Status & Health
```bash
bit --json status
bit --json doctor
```
Or MCP: `bit_status`, `bit_profiles`.

### 2. Search, Rank & Enqueue
```bash
bit --json search "Dune 2024" --prefer-res 2160p --prefer-source REMUX --min-seeders 5 --limit 10
bit --json add "<magnet-or-torrent>" --category movies --tags 4k
```
Or MCP: call `bit_search`, present top ranked hits with resolution/source/HDR/audio/size/seeders/freeleech, then call `bit_add_torrent(search_result_id="sr_1")`.

### 3. Monitor Progress Without Token-Burning Loops
```bash
bit --json --compact --fields hash,name,state,progress_pct,dl_speed,eta list --all-profiles
bit --jsonl watch <hash> --until-complete --interval 5s
```
Or MCP: `bit_list_torrents(compact=true)` and `bit_wait_progress(hash=..., timeout_sec=30)`.

### 4. Inspect & Audit PT / Blu-ray Releases
```bash
bit --json meta audit /path/to/release_or_file.torrent
bit --json meta create /path/to/BDMV_Folder -o release.torrent --private --source TRACKER --tracker https://tracker.example/announce
```

### 5. Control Files, Limits, Categories, Tags, and RSS
```bash
bit --json files <hash>
bit --json file-prio <hash> --indices 2,3 --priority skip
bit --json toggle <hash> --sequential --first-last
bit --json limit <hash> --dl 5242880 --ratio 2.0
bit --json rss run --dry-run
```
