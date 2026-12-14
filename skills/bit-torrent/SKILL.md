---
name: bit-torrent
description: Search, inspect, download, stream, audit, and manage torrents across native Rust librqbit and external qBittorrent, Transmission, Deluge, rTorrent, rqbit, and aria2 backends using the `bit` CLI or MCP server with strict PT/BD compliance guardrails.
---

# Using `bit` Safely as an AI Agent

Use `bit` (either via its 18 MCP tools or `--json` / `--fields` CLI flags) to manage BitTorrent downloads, search Prowlarr/Torznab/public indexers, run RSS rules, stream media over HTTP 206, and handle PT/Blu-ray compliance safely.

## Non-Negotiable Safety Rules

1. **Respect the PT Whitelist Guard**: Never bypass `PT_WHITELIST_BLOCKED` (`--allow-private-native`) for real private trackers. Private torrents (`info.private == 1`) must go to configured PT-whitelisted profiles (`qbittorrent`, `transmission`, `deluge`, `rtorrent`). Never spoof PeerID or User-Agent.
2. **Never Echo Passkeys or API Keys**: Use opaque `search_result_id` handles returned by `bit_search` when calling `bit_add_torrent`. Never paste raw tracker passkeys or indexer API keys into chat output.
3. **Preview Before Destructive Deletions**: Always call `bit_remove_torrents(dry_run=true)` or `bit rm --dry-run` first when `delete_files=true` or when torrents may be under H&R / `hr` / `keep` / `pt-perm` protection. Require explicit user confirmation before passing `confirm=true` / `--confirm`.
4. **Keep Context Small**: Pass `compact=true` (`--compact`) and `limit` on list queries; request `include` sections selectively (`properties`, `files`, `trackers`, `peers`, `pieces`, `webseeds`) only for the specific hash under investigation.

## Core Workflows

### 1. Search → Rank → Safe Enqueue
- MCP: Call `bit_search(query=..., prefer_resolution=..., prefer_source=..., freeleech_only=...)`, present top ranked candidates (size, seeders, HDR/audio tags, Freeleech), then call `bit_add_torrent(search_result_id="sr_N", ...)`.
- CLI: `bit find "Dune 2024" --prefer-resolution 2160p --freeleech --json --fields search_result_id,title,size,seeders,score`

### 2. Monitor & Triage Stalled Torrents
- Check global health: `bit_status` / `bit status --json`
- List stalled/error tasks: `bit_list_torrents(profile="all", state="stalled", compact=true)`
- Inspect tracker errors & peers: `bit_inspect_torrent(profile=..., hash=..., include=["trackers", "peers", "pieces"])`

### 3. PT / Blu-ray Pre-Upload Audit & Creation
- Audit folder or `.torrent`: `bit_inspect_or_audit_meta(target="/path/to/release", audit=true)` (checks BDMV/CERTIFICATE integrity, piece size ladder, and `.DS_Store`/junk files).
- Create compliant `.torrent`: `bit_create_torrent(input_path=..., output_path=..., trackers=[...], private=true, source="TRACKER")`

### 4. Safe Hardlink Cross-Seeding
- Plan candidates: `bit_plan_cross_seed(profile="all")` — never hardlink tasks below 100% completion.
- Add paused → hash recheck to 100% → start.

### 5. Embedded Full-Stack Web UI & qB WebAPI v2 Façade
- Start all-in-one daemon: `bit serve --listen 127.0.0.1:19090`
- Serves React+Tailwind Web UI at `/`, REST API + SSE + HTTP 206 Range streaming at `/api/v1/*`, drop-in qBittorrent WebAPI v2 compat at `/api/v2/*` (usable by Sonarr/Radarr/Autobrr), and Streamable HTTP MCP at `/mcp`.
