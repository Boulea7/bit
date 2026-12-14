# MCP Integration Guide

`bit` ships a Rust, spec-compliant **Model Context Protocol** server supporting protocol versions `2025-03-26` and `2024-11-05` over both **stdio** and **Streamable HTTP** (`/mcp`).

## Transport Modes

### 1. Local Stdio (Claude Desktop / Cursor / Codex / Antigravity)

```json
{
  "mcpServers": {
    "bit": {
      "command": "bit",
      "args": ["mcp", "--transport", "stdio"],
      "env": {
        "BIT_CONFIG": "~/.config/bit/config.yaml"
      }
    }
  }
}
```

### 2. Streamable HTTP (Embedded in `bit serve` or Standalone)

- **All-in-one daemon**: `bit serve --listen 127.0.0.1:19090` exposes MCP directly at `http://127.0.0.1:19090/mcp` alongside the embedded Web UI, `/api/v1/*`, and `/api/v2/*`.
- **Standalone MCP HTTP**: `bit mcp --transport http --listen 127.0.0.1:19091` exposes `http://127.0.0.1:19091/mcp`.

## Tool Catalog (18 Consolidated Tools)

`bit` consolidates qBittorrent's 50+ REST endpoints and PT/BD workflows into **18 focused tools** to preserve LLM tool-selection accuracy and context budget:

| Tool | Purpose |
|---|---|
| `bit_status` | Global transfer speeds, active counts, and profile health |
| `bit_profiles` | Configured backends, 1:1 capabilities, PT whitelist flags, routing rules |
| `bit_list_torrents` | Multi-profile filtered/sorted/paginated listing (`compact=true` default) |
| `bit_inspect_torrent` | Single torrent + selective `include`: `properties`, `files`, `trackers`, `peers`, `pieces`, `webseeds`, `stream_url` |
| `bit_add_torrent` | Add via magnet, URL, local path, base64, or opaque `search_result_id` with smart PT/BD routing |
| `bit_control_torrents` | Batch `start`, `stop`, `recheck`, `reannounce`, `queue_top/up/down/bottom`, `set_flags` |
| `bit_remove_torrents` | Safe delete with `dry_run=true` H&R/protected-tag preview and `confirm=true` gate |
| `bit_manage_files` | `set_file_priority`, `move`, `rename`, `rename_file`, `rename_folder`, `export`, `stream_url` |
| `bit_manage_taxonomy` | Categories and tags CRUD & batch assignment |
| `bit_manage_limits_and_prefs` | Per-torrent/global speed & ratio limits, alt-speed toggle, tracker CRUD, peer add/ban, preferences, logs |
| `bit_search` | Parallel Prowlarr/Torznab/public/qB-plugin search with quality ranking and secret-isolated `search_result_id` |
| `bit_manage_search_plugins` | qBittorrent Python search plugin list/install/uninstall/enable/disable/update |
| `bit_manage_rss` | Local & remote qBittorrent RSS feeds and auto-download rules (`dry_run` supported) |
| `bit_inspect_or_audit_meta` | Inspect `.torrent`/magnet or audit PT/BD compliance (piece ladder, BDMV/CERTIFICATE, junk files) |
| `bit_create_torrent` | Create PT/BD-compliant `.torrent` with automatic piece-size ladder |
| `bit_plan_cross_seed` | Safe hardlink cross-seeding plan (blocks incomplete tasks) |
| `bit_pt_whitelist` | Query curated PT/BD client whitelist & compliance database |
| `bit_wait_progress` | Bounded wait for completion progress (max 60s per call) |

## Resources (4) & Prompts (4)

- **Resources**: `torrent://status`, `torrent://profiles`, `torrent://torrents`, `torrent://whitelist`
- **Prompts**: `find-and-download`, `audit-pt-release`, `triage-stalled-torrents`, `safe-ratio-cleanup`

## Built-in Security Isolation

1. **Opaque Search Handles**: `bit_search` strips passkeys and API keys from every returned `download_url` and `magnet_uri`, returning an opaque `search_result_id` (`sr_1`, `sr_2`, ...) backed by an in-memory server cache. Agents pass `search_result_id` into `bit_add_torrent` without secrets ever entering the LLM transcript.
2. **BEP 27 PT Guard**: Private torrents are automatically steered to configured PT-whitelisted backends or rejected with `PT_WHITELIST_BLOCKED`.
3. **Destructive Confirmation Gate**: `bit_remove_torrents` rejects `delete_files=true` or protected-tag tasks (`hr`, `keep`, `pt-perm`) until `confirm=true` is explicitly provided after previewing.
