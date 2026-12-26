# bit

[简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · English · [日本語](README.ja.md) · [Русский](README.ru.md)

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

Manage BitTorrent downloads from a single Rust binary. Drop a torrent into the browser, check its progress in a terminal, and let an AI assistant query the same jobs over MCP.

## Choose a backend

- **Built-in engine** — Run `bit serve` for librqbit 9.1.0 with session persistence, fast resume, dynamic rate limits, piece maps and HTTP 206 media streaming.
- **Existing clients** — Use a named profile for each connection.

  qBittorrent (v4/v5) · Transmission · Deluge · rTorrent · BiglyBT · rqbit · aria2

## First run

Use the CI toolchain (Node.js 22, pnpm 12 and stable Rust with edition 2024 support). `make build` builds the React app in `web/dist` before compiling Rust. For an optimized binary at `target/release/bit`, use `make build-release`.

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./target/debug/bit serve --listen 127.0.0.1:19090
```

Leave the server running and open the [Web UI](http://127.0.0.1:19090/). Keep the listener on loopback because the default configuration has no authentication token. In a second terminal, run these checks from the repository root.

```bash
export PATH="$PWD/target/debug:$PATH"
curl -fsS http://127.0.0.1:19090/api/v1/health
bit doctor
bit status --json
```

Look for `"status":"ok"` in the health response, then check for `[OK] native` and per-profile capabilities in `doctor`. If you see `[ERR]`, compare the listening address with `profiles.native.url`, especially after changing ports.

## Add and inspect a download

Save a public Linux distribution torrent as `linux.torrent` or drag it into the browser and skip the first command. Replace `HASH` with the full hash from the listing.

```bash
bit add ./linux.torrent
bit ls --json --fields hash,name,progress,state
bit get HASH --include files,trackers,pieces
bit watch HASH --target 1.0 --jsonl
bit stream HASH 0
bit rm HASH --delete-files --dry-run
```

The last command only previews removal. Check seeding obligations and the protected tags `hr`, `keep` and `pt-perm`. By default, `bit rm` requires `--confirm` to remove files or protected jobs.

## Profiles and private trackers

Without a file, bit uses defaults. Run `bit config init` to create `~/.config/bit/config.yaml`. Add the profiles you need from the [example configuration](examples/config.example.yaml). Select the example qBittorrent profile with `--profile pt-qb`. YAML supports `${ENV_VAR}` substitution. Missing variables expand to empty strings.

The default policy blocks recognized private torrents on native, rqbit and aria2. Configure a client and version your tracker permits and review your routing rules. Never spoof PeerID or User-Agent. Check redaction before sharing logs.

## Automation

The Web UI manages tags, categories, tracker-domain filters, watch folders, bandwidth schedules, ratio groups, event hooks, IP blocklists, RSS rules, tuning presets and indexers, and lets you inspect files, peers and trackers. Operations vary by backend. Check the endpoints your qBittorrent or Transmission tools need before integrating them.

Use `bit auto ratio-run --json` to preview ratio rules and add `--apply` to run them once. With the [automation settings](examples/config.example.yaml#L136) enabled, `bit serve` scans watch folders every 10 seconds and applies ratio rules every 30 seconds. `bit auto watch-scan` imports torrents immediately.

| HTTP | URL |
| --- | --- |
| REST | `/api/v1/status` |
| SSE | `/api/v1/events` |
| Range | `/api/v1/stream/native/<hash>/<file_idx>` |
| qBittorrent WebAPI v2 | `/api/v2/app/webapiVersion` |
| Transmission RPC v17 | `/transmission/rpc` |
| MCP (Streamable HTTP) | `http://127.0.0.1:19090/mcp` |

The qBittorrent and Transmission APIs normally query and control `default_profile`. Routing rules can send new downloads to a different backend. Both APIs pass deletion requests to the backend without the CLI confirmation step. If Transmission returns HTTP 409, retry with the response’s `X-Transmission-Session-Id` header.

In the [MCP client example](examples/mcp-client-config.json), use absolute paths for the executable and `BIT_CONFIG`. For stdio, run `bit mcp --transport stdio` and keep `bit serve` running for native downloads. Pass the `search_result_id` from `bit_search` to `bit_add_torrent` to keep private download URLs out of model context.

## Guides and design

- [CLI reference](docs/guides/cli-reference.md) · [MCP integration](docs/guides/mcp-integration.md) · [Private trackers and Blu-ray](docs/guides/pt-workflow.md) · [Agent skill](skills/bit-torrent/SKILL.md)
- [Ecosystem survey](docs/research/01-existing-agent-torrent-landscape.md) · [Client matrix](docs/research/02-mainstream-clients-capability-matrix.md) · [Tracker policies](docs/research/03-pt-and-bd-tracker-compliance-guide.md) · [Architecture](docs/research/04-agent-native-architecture-and-spec.md)
- [Contributing](CONTRIBUTING.md) (`make web` → `make check`) · [MIT](LICENSE)
