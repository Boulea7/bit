# bit

[中文文档](README.zh-CN.md)

**An Agent-native BitTorrent client, multi-backend control plane, CLI, and MCP server written in Go.**

`bit` solves the core split in the BitTorrent ecosystem: standalone CLI engines work out of the box for public torrents but get rejected on strict Private Trackers (PT/BD), while thin MCP wrappers require an external client and miss search, routing, passkey hygiene, and full qBittorrent parity.

`bit` combines a **built-in pure-Go BitTorrent engine** (`anacrolix/torrent` + HTTP Range streaming) with **full-parity adapters for PT-whitelisted daemons** (`qBittorrent v4/v5`, `Transmission`, `Deluge`, `rTorrent`, plus `rqbit` and `aria2`), behind one deterministic CLI and one token-efficient Model Context Protocol (MCP) server.

---

## Key Capabilities

- **Dual-Mode Engine & Smart Multi-Backend Routing**
  - **Built-in Native Engine (`bit daemon`)**: Zero external dependencies for public BT, magnets, Linux ISOs, datasets, per-file priorities, rate limiters, persistent resume state, and live HTTP Range streaming.
  - **Six External Client Adapters**:
    - **qBittorrent WebUI API v2** (full parity: auto-detects v4 `pause/resume` vs v5 `stop/start`, cookie + v5.2 Bearer auth, files, trackers, peers, piece states, queue, limits, share limits, sequential, first/last piece, force-start, super-seeding, Auto-TMM, categories, tags, RSS, search plugins, preferences, logs).
    - **Transmission RPC** (409 session-ID negotiation, labels, limits, queue, verify, reannounce, move, rename).
    - **Deluge Web JSON-RPC** (cookie auth, labels, queue, limits, file priorities, move, recheck).
    - **rTorrent XML-RPC** (`d.multicall2`, `f.multicall`, `t.multicall`, `load.raw_start`, categories, throttles).
    - **rqbit HTTP REST API** (file selection + native HTTP stream URLs).
    - **aria2 JSON-RPC 2.0** (secret token auth, active/waiting/stopped aggregation, speed limits).
- **PT & Blu-ray (BDMV / BD ISO) Compliance Guardrails**
  - **BEP 27 Private Torrent Guard**: Automatically blocks `info.private == 1` torrents from entering non-whitelisted engines (`native`, `rqbit`, `aria2`) and routes them to configured PT-whitelisted profiles (`qbittorrent`, `transmission`, `deluge`, `rtorrent`). Never spoofs PeerID or User-Agent.
  - **Automatic Passkey & Secret Redaction**: Redacts tracker passkeys, Prowlarr/Jackett API keys, and Basic Auth credentials across CLI outputs, MCP tool responses, logs, and errors.
  - **Offline Metadata, Creation & PT/BD Auditor (`bit meta`)**: Pure-Go Bencode parser/creator with PT/BD piece-size ladder (16 MiB / 32 MiB), `BDMV`/`CERTIFICATE` structure verification, OS junk file detection (`.DS_Store`, `Thumbs.db`), and safe hardlink `cross-seed plan`.
  - **Destructive Action Confirmation Gate**: `bit remove` and `bit_remove_torrents` support `--dry-run`, flag H&R / protected tags (`hr`, `keep`, `pt-perm`), and require explicit confirmation before deleting files or protected torrents.
- **One-Stop Resource Discovery & Automation**
  - Parallel search across **Prowlarr**, **Torznab / Jackett**, **qBittorrent search plugins**, **TorrentCSV**, **Bitmagnet**, and **Nyaa**, with infohash deduplication.
  - Built-in media release parser & ranker (2160p/1080p, BDMV/BD-ISO/REMUX/BluRay/WEB-DL, HEVC/AV1/AVC, DoVi/HDR10+, TrueHD Atmos/DTS-HD MA, freeleech, seeder health).
  - Secret-isolated MCP search-to-add flow (`search_result_id` lets agents enqueue private indexer hits without ever seeing raw API keys or passkeys).
  - Local qBittorrent-compatible **RSS auto-download rule engine** (plus remote qBittorrent RSS management).
- **Agent-First Interfaces**
  - **CLI**: `--json`, `--jsonl`, `--fields` projection, `--compact`, `--quiet`, structured exit codes, and streaming `bit watch` events.
  - **MCP Server (`bit mcp`)**: 17 consolidated tools, 4 MCP Resources, 4 MCP Prompts over **stdio** and **Streamable HTTP**.
  - **Ready-to-Install Agent Skill**: Included in [`skills/bit-torrent/SKILL.md`](skills/bit-torrent/SKILL.md).

---

## Research & Architecture Reports

This repository includes four in-depth technical reports documenting the ecosystem audit, client capability parity, PT/BD rules, and `bit`'s architecture:

1. [01 — Existing Agent / MCP / CLI Torrent Landscape & Gap Analysis](docs/research/01-existing-agent-torrent-landscape.md)
2. [02 — Mainstream BitTorrent Clients & Full Capability Parity Matrix](docs/research/02-mainstream-clients-capability-matrix.md)
3. [03 — PT & Blu-ray (BDMV / BD ISO) Tracker Whitelist & Compliance Guide](docs/research/03-pt-and-bd-tracker-compliance-guide.md)
4. [04 — `bit` Agent-Native Architecture & Design Specification](docs/research/04-agent-native-architecture-and-spec.md)

Additional guides:
- [CLI Reference](docs/guides/cli-reference.md)
- [MCP Integration Guide](docs/guides/mcp-integration.md)
- [PT & BD Multi-Backend Workflow Guide](docs/guides/pt-workflow.md)

---

## Installation

Requires Go 1.24+.

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./bin/bit version
```

Or install into `$GOPATH/bin`:

```bash
make install
```

---

## Quick Start

### 1. Standalone Public BT (Zero External Client Required)

```bash
# Terminal 1: Start built-in native BitTorrent engine + HTTP Range streamer
bit daemon

# Terminal 2: Add a public torrent or magnet, monitor progress, or stream
bit add "magnet:?xt=urn:btih:..." --sequential
bit list --compact
bit watch <hash> --jsonl --until-complete
bit stream <hash> --file 0
```

### 2. Multi-Backend PT/BD Setup

Copy [`examples/config.example.yaml`](examples/config.example.yaml) to `~/.config/bit/config.yaml` (or run `bit config init`), configure your `pt-qb` / `nas-tr` / `prowlarr` credentials via environment variables, and verify:

```bash
bit doctor
bit whitelist
bit search "Dune 2024" --prefer-res 2160p --prefer-source REMUX --freeleech
bit meta audit /path/to/release.torrent
```

### 3. Connect an AI Agent via MCP

See [`examples/mcp-client-config.json`](examples/mcp-client-config.json) and [MCP Integration Guide](docs/guides/mcp-integration.md):

```bash
# Stdio (for Claude Code, Codex, Cursor, Antigravity)
bit mcp --transport stdio

# Streamable HTTP
bit mcp --transport http --addr 127.0.0.1:19091
```

---

## Verification

```bash
make check   # gofmt + go vet + go test -race ./...
```

The test suite verifies:
- Live loopback BitTorrent P2P transfer with the built-in native engine (`internal/engine`)
- Local daemon bearer auth and HTTP 206 Range streaming (`internal/daemon`)
- Contract tests for all 6 external client adapters (`qbittorrent` v4 & v5, `transmission` 409 handshake, `deluge`, `rtorrent` XML-RPC, `rqbit`, `aria2`)
- Pure-Go Bencode, `.torrent` creation, BDMV/PT compliance audit, passkey redaction, and release parser
- Parallel Torznab/TorrentCSV search aggregation, RSS auto-download deduplication, and multi-backend PT routing
- End-to-end CLI and MCP (stdio + Streamable HTTP) integration tests

---

## License

[MIT](LICENSE)
