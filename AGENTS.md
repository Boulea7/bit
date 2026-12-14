# Repository Guidelines for Agents

## Overview
`bit` is an Agent-native BitTorrent client and multi-backend control plane written in Go. It provides:
- A built-in BitTorrent engine (`internal/engine`, backed by `anacrolix/torrent`) for standalone public BT downloads and streaming.
- Full-parity adapters (`internal/adapters/*`) for PT-whitelisted and headless daemons (qBittorrent v4/v5, Transmission, Deluge, rTorrent, rqbit, aria2).
- PT/BD compliance guards (`internal/ptguard`, `internal/torrentmeta`), release parsing (`internal/release`), Torznab/Prowlarr/public search aggregation (`internal/search`), RSS auto-download rules (`internal/rss`), and multi-backend routing (`internal/router`).
- A scriptable/Agent-friendly CLI (`internal/cli`) and a spec-compliant MCP server (`internal/mcp`, stdio + Streamable HTTP).

## Non-Negotiable Safety Rules
1. **Never spoof PeerID or User-Agent**: Private trackers treat client spoofing as cheating and ban accounts permanently. `internal/ptguard` must block `info.private == 1` torrents from entering non-whitelisted engines by default and route them to configured PT-whitelisted backends.
2. **Always redact secrets and passkeys**: Tracker announce URLs with passkeys, API keys, cookies, and RPC secrets must pass through `internal/core.RedactURL` / `RedactString` before entering CLI outputs, MCP responses, or logs.
3. **Gate destructive operations**: Deleting files (`delete_files=true`), shutting down daemons, or mutating global preferences must support `dry_run` and explicit confirmation.

## Code Conventions
- Keep comments and docstrings in concise English without emoji; explain business intent, implicit constraints, and state transitions rather than restating syntax.
- Every external client adapter must include `httptest`-based contract tests covering authentication, error paths, and core operations.
- Run `make check` (`gofmt`, `go vet`, `go test -race ./...`) before finishing any change.
