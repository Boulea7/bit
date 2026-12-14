# Report 04: Architecture & Specification for `bit` (v0.2.0 — Rust Full-Stack Edition)

**Date**: 2026-12-15  
**Target Repository**: `https://github.com/Boulea7/bit`  
**Implementation Language**: Rust (edition 2024, 8-crate Cargo workspace) + React 19 / TypeScript / Tailwind CSS v4 (embedded via `rust-embed`)

---

## 1. Design Thesis

Based on Reports [01](./01-existing-agent-torrent-landscape.md), [02](./02-mainstream-clients-capability-matrix.md), and [03](./03-pt-and-bd-tracker-compliance-guide.md), an Agent-native BitTorrent platform must satisfy **four** architectural requirements simultaneously:

1. **Single-Binary Full-Stack Experience (`bit serve`)**: One compiled Rust binary ships the native BitTorrent engine (`librqbit 9.1.0`), full-stack React+Tailwind Web UI (`web/dist` embedded via `rust-embed`), REST API + SSE telemetry + HTTP 206 Range media streaming (`/api/v1/*`), drop-in qBittorrent WebAPI v2 compatibility façade (`/api/v2/*`), and Streamable HTTP MCP server (`/mcp`).
2. **1:1 Mainstream Daemon Parity + Honest PT Compliance**: Instead of spoofing PeerID/User-Agent (an instant permanent ban on private trackers), `bit` enforces BEP 27 (`bit-core::ptguard` + `bit-engine`) and routes private torrents cleanly to configured PT-whitelisted backends (`qbittorrent` v4/v5, `transmission`, `deluge`, `rtorrent`) while also supporting `rqbit` and `aria2` for public/HTTP workloads.
3. **Minimal Daily CLI + Full 1:1 Power CLI (`bit-cli`)**: Daily operations take 2 words (`bit ls`, `bit add`, `bit get`, `bit rm`, `bit find`, `bit serve`, `bit mcp`), while every qBittorrent WebAPI v2 capability (files, priorities, trackers CRUD, peers add/ban, piece maps/hashes, webseeds, rename file/folder, queue, per-torrent/global limits, alt-speed, categories, tags, preferences, logs, search plugins, remote/local RSS, `.torrent` create/audit, cross-seed planning) is exposed with `--json`, `--jsonl`, `--fields`, `--compact`, and semantic exit codes.
4. **Context-Efficient, Secret-Isolated MCP (`bit-mcp`)**: 18 consolidated tools, 4 resources, and 4 prompts conforming to MCP `2025-03-26` & `2024-11-05` with opaque `search_result_id` handles so tracker passkeys and indexer API keys never enter LLM transcripts.

---

## 2. Rust Workspace & Frontend Topology

```text
bit/
├── Cargo.toml                 # Rust 2024 workspace (8 crates)
├── web/                       # React 19 + TypeScript + Tailwind v4 + Vite 6
│   └── dist/                  # Embedded into bit-server at compile time via rust-embed
├── crates/
│   ├── bit-core/              # Canonical types, Backend trait, bencode, torrentmeta, release parser, redact, config, ptguard
│   ├── bit-engine/            # Native Rust engine wrapping librqbit 9.1.0 + JSON sidecar metadata + FileStream
│   ├── bit-adapters/          # 1:1 qBittorrent v4/v5, Transmission, Deluge, rTorrent, rqbit, aria2, BitRemoteClient
│   ├── bit-discover/          # Parallel search aggregator (Prowlarr/Torznab/qB/public) + SearchCache + RSS rules
│   ├── bit-router/            # Multi-profile pool, smart PT/BD routing rules, H&R delete preview, cross-seed planner
│   ├── bit-mcp/               # MCP 2025-03-26 / 2024-11-05 server (stdio + Streamable HTTP /mcp)
│   ├── bit-server/            # Axum server: embedded Web UI, /api/v1/*, /api/v2/* qB compat, SSE, HTTP 206 streaming
│   └── bit-cli/               # `bit` binary: minimal + full CLI, `bit serve`, `bit mcp`
├── docs/
│   ├── research/              # Reports 01–04
│   └── guides/                # CLI, MCP, and PT/BD workflow guides
├── skills/bit-torrent/        # Agent Skill (SKILL.md)
└── examples/                  # YAML config & MCP client config examples
```

---

## 3. Canonical `Backend` Trait & 1:1 Capability Parity

`bit-core::backend::Backend` models the full superset of mainstream BitTorrent operations:

| Domain | Operations | Native (`librqbit`) | qBittorrent v4/v5 | Transmission | Deluge | rTorrent | rqbit | aria2 |
|---|---|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| Lifecycle | `list`, `get`, `properties`, `add`, `start`, `stop`, `remove`, `recheck`, `reannounce` | Full | Full (auto v4/v5) | Full | Full | Full | Full | Full |
| Files & Media | `files`, `set_file_priority`, `rename_file`, `rename_folder`, `stream_url` | Full (+HTTP 206) | Full (no stream) | Files+Prio+Rename | Files+Prio+Rename | Files+Prio | Files+Prio+Stream | Files |
| Swarm & Pieces | `trackers` CRUD, `peers`, `add_peers`, `ban_peers`, `piece_states`, `piece_hashes`, `webseeds`, `export` | Full | Full | Trackers+Peers+Export | Trackers+Peers+Move | Trackers+Move | Basic | Basic |
| Taxonomy & Queue | `categories` CRUD, `tags` CRUD, `queue` (top/up/down/bottom), `flags`, `limits` | Full (sidecar+engine) | Full | Queue+Labels+Limits | Label+Queue+Limits | Custom1+Limits | — | Limits |
| Daemon Ops | `transfer_stats`, `global_limits`, `alt_speed`, `preferences`, `logs`, `peer_logs`, `rss`, `search_plugins` | Full (local RSS) | Full | Stats+Alt+Prefs | Stats+Prefs | Stats+Limits | Stats | Stats+Prefs |
| PT Compliance | Default `pt_whitelisted` | `false` (blocked) | `true` | `true` | `true` | `true` | `false` | `false` |

---

## 4. Non-Negotiable Security & Safety Architecture

1. **Zero Client Spoofing**: `bit-engine` announces honestly as `bit/0.2` (`-BT0200-`). Both `bit-router` and `bit-engine` independently enforce BEP 27 private-flag blocking on non-whitelisted backends (`ErrorCode::PtWhitelistBlocked`, exit code `4`).
2. **Defense-in-Depth Secret Redaction**: `bit_core::redact` scrubs passkeys in query strings (`?passkey=`, `authkey`, `apikey`, `torrent_pass`, `token`, `sig`), 32–64-char hex/alphanumeric path segments (`/announce/<key>`), HTTP Basic Auth credentials, and magnet `tr=` URLs across CLI output, REST JSON, Web UI, logs, and MCP responses.
3. **Opaque Search Handles**: `bit-discover::search::SearchCache` maps short-lived opaque IDs (`sr_1`, ...) to secret-bearing indexer URLs inside server memory so LLM agents can search private Prowlarr/Torznab indexers and enqueue downloads without ever seeing a passkey or API key.
4. **Destructive Confirmation Gates**: Deleting files (`delete_files=true`), deleting tasks tagged `hr`/`keep`/`pt-perm`, or mutating backend preferences require preview/dry-run and explicit confirmation (`--confirm` / `confirm=true` / Web UI modal).

---

## 5. Full-Stack Web UI & qBittorrent WebAPI v2 Façade

Running `bit serve` starts an Axum server on `127.0.0.1:19090` (configurable) serving:
- **`/`**: Embedded dark-theme React + TypeScript + Tailwind v4 Web UI featuring multi-profile transfer table, live SVG throughput sparkline, Alt-Speed toggle, PT Guard badge, 6-tab qBittorrent-grade Inspector Drawer (General + visual Piece Map grid + flags + export, Trackers CRUD, Peers + Add/Ban, Content/Files + priority + HTTP 206 Stream button, WebSeeds, Limits/Move/Rename), Drag-and-drop Add Modal, Safe Delete Modal with H&R warnings, Search Hub, RSS Rules, PT/BD Meta Audit/Create + Cross-Seed + Whitelist DB, Profiles/Doctor capability matrix, Preferences editor, and Main/Peer Logs viewer.
- **`/api/v1/*`**: Complete JSON API, SSE live stream (`/api/v1/events`), and real HTTP 206 Partial Content byte-range streaming (`/api/v1/stream/{profile}/{hash}/{file_idx}`).
- **`/api/v2/*`**: Drop-in qBittorrent WebUI API v2 compatibility endpoints (`/app/version`, `/app/webapiVersion`, `/app/preferences`, `/auth/login`, `/transfer/info`, `/torrents/info`, `/torrents/add`, `/torrents/stop`, `/torrents/start`, `/torrents/pause`, `/torrents/resume`, `/torrents/delete`, `/torrents/recheck`, `/torrents/reannounce`, `/torrents/files`, `/torrents/trackers`, `/torrents/pieceStates`, `/torrents/categories`, `/torrents/tags`, `/sync/maindata`) so Sonarr, Radarr, Lidarr, Autobrr, and third-party qBittorrent UIs can talk to `bit` directly.
- **`/mcp`**: Streamable HTTP MCP endpoint.
