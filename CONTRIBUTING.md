# Contributing to bit

## Find the relevant code

Follow a request from the interface through the router to a backend.

| Area | Entry points |
| --- | --- |
| Commands, flags, structured output | [CLI](crates/bit-cli/src/commands.rs) · [dispatch](crates/bit-cli/src/main.rs) · [output](crates/bit-cli/src/output.rs) |
| Browser and HTTP | [React UI](web/src/App.tsx) · [API client](web/src/api.ts) · [Axum routes](crates/bit-server/src/lib.rs) · [qBittorrent](crates/bit-server/src/qb_compat.rs) · [Transmission](crates/bit-server/src/tr_compat.rs) |
| Watch folders, ratio rules and schedules | [Automation UI](web/src/components/AutomationView.tsx) · [rule evaluation](crates/bit-router/src/automation.rs) |
| MCP tools, resources and prompts | [MCP server](crates/bit-mcp/src/lib.rs) · [integration guide](docs/guides/mcp-integration.md) |
| Routing, backend capabilities and persistence | [Router](crates/bit-router/src/lib.rs) · [Backend trait](crates/bit-core/src/backend.rs) · [adapters](crates/bit-adapters/src/) · [native engine](crates/bit-engine/src/lib.rs) |
| Search, feeds and tracker policy | [Discovery](crates/bit-discover/src/) · [PT guard](crates/bit-core/src/ptguard.rs) · [redaction](crates/bit-core/src/redact.rs) |

## Build and test

Use Node.js 22, pnpm 12 and stable Rust with rustfmt and Clippy, as in [CI](.github/workflows/ci.yml). Run from the repository root.

```bash
make web
make check
cargo build -p bit-cli
```

Build the frontend first on a fresh checkout and after UI changes. Rust embeds the assets from `web/dist`. The [Makefile](Makefile) runs formatting checks, Clippy with warnings denied and the workspace tests through `make check`. For focused checks, run `cargo test -p bit-router automation_watch_folder` for imports or `cargo test -p bit-server serves_embedded_web_ui` for the UI and compatibility APIs. For a manual smoke test, follow [First run](README.md#first-run) and verify both HTTP health and profile reachability.

## Prepare a pull request

- Describe the affected interfaces, backend and version, the behavior before and after the change, and the checks you ran. Distinguish mock coverage from tests with a running daemon.
- For an adapter, use mock-server contract tests for authentication, failures and core operations. Check that capability flags match supported calls.
- Preserve honest client identification and default private-torrent restrictions. Exercise preview and confirmation paths for destructive changes with disposable fixtures. Use synthetic secrets in redaction tests and check logs and structured output before sharing them.
- Keep the [CLI guide](docs/guides/cli-reference.md), [examples](examples/) and translated READMEs consistent with user-facing changes. See the [repository guidelines](AGENTS.md) and [MIT license](LICENSE).
