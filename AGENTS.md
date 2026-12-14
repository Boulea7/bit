# Repository Guidelines for Agents

## Overview
`bit` is an Agent-native BitTorrent client, 1:1 multi-backend control plane, and embedded full-stack Web UI written in Rust (edition 2024) + React/TypeScript/Tailwind:
- `crates/bit-core`: Canonical 1:1 domain model, async `Backend` trait, Bencode codec, `.torrent` inspect/create/audit (PT/BD piece ladder & BDMV checks), media release parser, passkey/secret redactor, YAML config with `${ENV_VAR}`, and BEP 27 PT compliance guard.
- `crates/bit-engine`: Built-in pure-Rust BitTorrent engine powered by `librqbit 9.1.0` with session persistence, fastresume, dynamic rate limits, piece bitmaps, peer stats, honest `bit/0.2` identity, BEP 27 guard, and seekable `FileStream`.
- `crates/bit-adapters`: Full-parity external adapters for PT-whitelisted and headless daemons (qBittorrent v4/v5 WebAPI v2, Transmission RPC, Deluge Web JSON-RPC, rTorrent XML-RPC, rqbit REST, aria2 JSON-RPC 2.0) plus `BitRemoteClient` for talking to a running `bit serve` daemon.
- `crates/bit-discover`: Parallel search aggregation (Prowlarr, Torznab/Jackett, qBittorrent plugins, TorrentCSV, Bitmagnet, Nyaa) with `SearchCache` opaque `search_result_id` secret isolation, plus local RSS/Atom rule automation.
- `crates/bit-router`: Multi-profile orchestrator with smart PT/BD routing rules, H&R/protected-tag deletion preview, and hardlink cross-seed planner.
- `crates/bit-mcp`: Spec-compliant MCP (`2025-03-26` & `2024-11-05`) server over stdio and Streamable HTTP (`/mcp`) with 18 tools, 4 resources, and 4 prompts.
- `crates/bit-server`: Axum full-stack daemon embedding `web/dist` via `rust-embed`, exposing `/api/v1/*` (REST, SSE telemetry, HTTP 206 Range streaming), `/api/v2/*` (qBittorrent WebAPI v2 compatibility façade), and `/mcp`.
- `crates/bit-cli`: Minimal daily CLI (`ls`, `add`, `get`, `start`, `stop`, `rm`, `find`, `watch`, `serve`, `mcp`) and full 1:1 power commands with `--json`, `--jsonl`, `--fields`, `--compact`, and semantic exit codes.
- `web/`: React 19 + TypeScript + Tailwind CSS v4 + Vite 6 full-stack Web UI compiled into `web/dist` and embedded directly into the `bit` binary.

## Non-Negotiable Safety Rules
1. **Never spoof PeerID or User-Agent**: Private trackers treat client spoofing as cheating and ban accounts permanently. `bit-core::ptguard` and `bit-engine` must block `info.private == 1` torrents from entering non-whitelisted engines by default and route them to configured PT-whitelisted backends.
2. **Always redact secrets and passkeys**: Tracker announce URLs with passkeys, API keys, cookies, and RPC secrets must pass through `bit_core::redact::redact_url` / `redact_string` before entering CLI outputs, REST/Web UI payloads, MCP responses, or logs.
3. **Gate destructive operations**: Deleting files (`delete_files=true`), removing H&R/protected-tag tasks, or mutating global preferences must support preview/dry-run and explicit confirmation.

## Build & Verification
- Always build `web/dist` (`cd web && pnpm build`) before compiling Rust if frontend files changed (`rust-embed` embeds `web/dist` at compile time).
- Every external client adapter in `crates/bit-adapters` must include mock-server contract tests covering authentication, error paths, and core operations.
- Run `make check` (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`) before finishing any change.
- Keep code comments and docstrings in concise English without emoji; explain business intent, implicit constraints, and state transitions rather than restating syntax.
