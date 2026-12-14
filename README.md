# bit

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

**`bit`** is an Agent-native BitTorrent client, **1:1 multi-backend control plane**, and **embedded full-stack Web UI** written in **Rust** (edition 2024) + **React / TypeScript / Tailwind CSS**.

One single compiled binary ships:
- **Built-in pure-Rust BitTorrent engine** (`librqbit 9.1.0`) with session persistence, fastresume, dynamic rate limits, piece bitmaps, peer stats, and real **HTTP 206 Partial Content** media streaming.
- **Full-stack embedded Web UI** (`bit serve` → `http://127.0.0.1:19090/`) compiled directly into the Rust binary via `rust-embed`, aligned 1:1 with qBittorrent / VueTorrent: live SSE stream, global drag-and-drop `.torrent` upload, right-click context menu, keyboard shortcuts, bottom status bar (DHT nodes + real disk free space + clickable global speed limits), full category/tag CRUD, 6-tab inspector (full proportional piece map, SHA-1 piece hashes, trackers add/edit/remove, peers add/ban, batch file select/skip/rename + inline HTML5 HTTP 206 stream player, webseeds, limits/move/rename), search hub + qB search plugin manager, interactive local & remote RSS CRUD, interactive Profiles/Indexers/Routing Rules management, `.torrent`/magnet inspector + PT/BD audit/create/cross-seed, tabbed settings, and filtered live logs.
- **Drop-in qBittorrent WebAPI v2 façade (`/api/v2/*`, 65+ endpoints)**: full `/sync/maindata`, `/sync/torrentPeers`, `/app/*`, `/transfer/*`, `/torrents/*` (v4 & v5), `/log/*`, `/rss/*`, and `/search/*` parity so Sonarr, Radarr, Lidarr, Autobrr, VueTorrent, and qbit_manage can integrate directly.
- **1:1 adapters for 6 external daemons**: qBittorrent (v4 & v5 auto-detected), Transmission, Deluge, rTorrent (XML-RPC), rqbit, and aria2.
- **Minimal daily CLI + full 1:1 power CLI** with `--json`, `--jsonl`, `--fields`, `--compact`, and semantic exit codes.
- **Spec-compliant MCP server** (`2025-03-26` & `2024-11-05`) over stdio and Streamable HTTP (`/mcp`) with **18 consolidated tools**, **4 resources**, and **4 prompts**.
- **Strict PT & Blu-ray (BDMV / BD ISO) safety guardrails**: BEP 27 private-torrent auto-routing/blocking, zero PeerID/User-Agent spoofing, automatic passkey/API-key redaction, opaque `search_result_id` handles, and H&R/protected-tag deletion confirmations.

English | [简体中文](./README.zh-CN.md)

---

## Research Reports Included

This repository contains four full research and architecture reports grounded in 2026 ecosystem verification:

1. **[01 — Existing Agent-Friendly Torrent Ecosystem Survey](./docs/research/01-existing-agent-torrent-landscape.md)**: Analysis of existing MCP servers, CLI wrappers, and open-source clients, plus the 8 core gaps.
2. **[02 — Mainstream BitTorrent Clients 1:1 Capability Matrix](./docs/research/02-mainstream-clients-capability-matrix.md)**: 48-feature matrix covering qBittorrent, Transmission, Deluge, rTorrent/ruTorrent, BiglyBT, PicoTorrent, rqbit, aria2, Tixati, and μTorrent.
3. **[03 — Private Tracker (PT) & Blu-ray (BDMV / BD ISO) Compliance Guide](./docs/research/03-pt-and-bd-tracker-compliance-guide.md)**: NexusPHP/UNIT3D/Gazelle whitelists, PeerID/UA rules, `libtorrent 1.2 vs 2.0`, BDMV/BD ISO piece ladders, H&R rules, and safe hardlink cross-seeding.
4. **[04 — `bit` Rust Full-Stack Architecture & Specification](./docs/research/04-agent-native-architecture-and-spec.md)**: Crate topology, canonical `Backend` trait, security isolation model, and API/MCP specs.

Additional guides & agent assets:
- [CLI Reference](./docs/guides/cli-reference.md)
- [MCP Integration Guide](./docs/guides/mcp-integration.md)
- [PT & Blu-ray Multi-Backend Workflow](./docs/guides/pt-workflow.md)
- [Agent Skill (`skills/bit-torrent/SKILL.md`)](./skills/bit-torrent/SKILL.md)
- [Example Config (`examples/config.example.yaml`)](./examples/config.example.yaml)

---

## Quick Start

### Build From Source (Web UI + Rust Single Binary)

Requires Node.js 20+, `pnpm`, and Rust 1.85+ (edition 2024).

```bash
git clone https://github.com/Boulea7/bit.git
cd bit

# Build embedded React Web UI (web/dist) and compile the single `bit` binary
make build
# Or optimized release binary:
make build-release
```

### 1. Start the Full-Stack Server (Web UI + Native Engine + APIs + MCP)

```bash
./target/debug/bit serve --listen 127.0.0.1:19090
```

This starts everything in one process:
- **Web UI**: `http://127.0.0.1:19090/`
- **Control Plane REST & SSE**: `http://127.0.0.1:19090/api/v1/status`
- **HTTP 206 Range Streaming**: `http://127.0.0.1:19090/api/v1/stream/native/<hash>/<file_idx>`
- **qBittorrent WebAPI v2 Compat**: `http://127.0.0.1:19090/api/v2/app/webapiVersion`
- **MCP Streamable HTTP**: `http://127.0.0.1:19090/mcp`

### 2. Minimal Daily CLI

```bash
bit config init                                       # Generate ~/.config/bit/config.yaml
bit status                                            # Global speed & profile health
bit ls --json --fields hash,name,progress,state       # Projected JSON for scripts/agents
bit add "magnet:?xt=urn:btih:..." --category linux    # Smart-routed add with PT guard
bit get <hash> --include files,trackers,pieces        # Full torrent inspection
bit find "Dune 2024" --prefer-resolution 2160p --freeleech
bit watch <hash> --target 1.0 --jsonl                 # Stream progress events
bit rm <hash> --delete-files --dry-run                # Preview H&R & protected tags first
bit rm <hash> --delete-files --confirm                # Confirmed deletion
bit stream <hash> 0                                   # Get HTTP 206 stream URL
```

### 3. Connect an AI Agent via MCP

Add to Claude Desktop, Cursor, Codex, or Antigravity (`examples/mcp-client-config.json`):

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

Or connect via Streamable HTTP at `http://127.0.0.1:19090/mcp` while `bit serve` is running.

---

## Architecture & Workspace Layout

```text
bit/
├── Cargo.toml                 # Rust 2024 workspace (8 crates)
├── web/                       # React 19 + TypeScript + Tailwind v4 + Vite 6 Web UI
├── crates/
│   ├── bit-core/              # Canonical 1:1 types, Backend trait, bencode, torrentmeta, release parser, redact, config, ptguard
│   ├── bit-engine/            # Native pure-Rust engine wrapping librqbit 9.1.0 + JSON sidecar metadata + FileStream
│   ├── bit-adapters/          # qBittorrent v4/v5, Transmission, Deluge, rTorrent, rqbit, aria2, BitRemoteClient
│   ├── bit-discover/          # Parallel search aggregator (Prowlarr/Torznab/qB/public) + SearchCache + RSS rules
│   ├── bit-router/            # Smart PT/BD router, multi-profile pool, H&R delete preview, cross-seed planner
│   ├── bit-mcp/               # MCP 2025-03-26 / 2024-11-05 server (18 tools, 4 resources, 4 prompts)
│   ├── bit-server/            # Axum server embedding web/dist + /api/v1 + /api/v2 (qB compat) + /mcp
│   └── bit-cli/               # `bit` binary: minimal daily CLI + full 1:1 power commands
├── docs/                      # Research reports (01–04) & guides
├── skills/bit-torrent/        # Agent Skill (SKILL.md)
└── examples/                  # Starter YAML & MCP configs
```

## Non-Negotiable PT / Security Rules

1. **Zero PeerID / User-Agent Spoofing**: `bit`'s built-in engine identifies honestly as `bit/0.2`. Private torrents (`info.private == 1` or passkey URLs) are blocked on non-whitelisted engines (`native`, `rqbit`, `aria2`) by default and automatically routed to configured PT-whitelisted backends (`qbittorrent`, `transmission`, `deluge`, `rtorrent`).
2. **Passkey & API Key Redaction**: Passkeys in announce URLs, path segments, HTTP Basic Auth, and magnet trackers are scrubbed automatically across CLI, Web UI, REST API, logs, and MCP responses. `bit_search` returns opaque `search_result_id` handles so private indexer secrets never enter LLM context.
3. **Destructive Action Confirmation**: Removing local files (`delete_files=true`), deleting torrents tagged `hr` / `keep` / `pt-perm`, or modifying daemon preferences requires explicit preview and confirmation.

## Development & Verification

```bash
make web      # Build React Web UI into web/dist
make check    # cargo fmt --check && cargo clippy -D warnings && cargo test --workspace
```

## License

MIT
