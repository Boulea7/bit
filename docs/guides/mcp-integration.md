# MCP Integration Guide

`bit` ships a built-in Model Context Protocol (MCP) server (`bit mcp`) supporting both **stdio** and **Streamable HTTP** (`2025-03-26` / `2024-11-05`).

## 1. Stdio Mode (Claude Code, Codex, Cursor, Antigravity)

Add the following server block to your MCP client configuration:

```json
{
  "mcpServers": {
    "bit": {
      "command": "bit",
      "args": ["mcp", "--transport", "stdio"],
      "env": {
        "BIT_CONFIG": "/Users/yourname/.config/bit/config.yaml"
      }
    }
  }
}
```

## 2. Streamable HTTP Mode (Remote / Containerized Agents)

Start a standalone HTTP MCP server:

```bash
bit mcp --transport http --addr 127.0.0.1:19091
```

Or run the built-in native BitTorrent daemon and MCP HTTP endpoint together in one process:

```bash
bit daemon --with-mcp --mcp-addr 127.0.0.1:19091
```

The endpoint listens on `POST http://127.0.0.1:19091/mcp` and issues `Mcp-Session-Id` headers on `initialize`.

## 3. Exposed MCP Capabilities

### Tools (17 consolidated tools)
- **Observation**: `bit_status`, `bit_profiles`, `bit_list_torrents`, `bit_inspect_torrent`, `bit_wait_progress`
- **Lifecycle & Files**: `bit_add_torrent`, `bit_control_torrents`, `bit_remove_torrents`, `bit_manage_files`
- **Organization & Limits**: `bit_manage_taxonomy`, `bit_manage_limits_and_prefs`
- **Discovery & Automation**: `bit_search`, `bit_manage_rss`
- **PT/BD Compliance & Tooling**: `bit_inspect_or_audit_meta`, `bit_create_torrent`, `bit_plan_cross_seed`, `bit_pt_whitelist`

### Resources (4 URIs)
- `torrent://status`
- `torrent://profiles`
- `torrent://torrents`
- `torrent://whitelist`

### Prompts (4 templates)
- `find-and-download`
- `audit-pt-release`
- `triage-stalled-torrents`
- `safe-ratio-cleanup`

## 4. Secret Isolation for Private Indexers

When an agent calls `bit_search`, `bit` redacts tracker passkeys and Prowlarr/Jackett API keys from every returned URL, and issues an opaque handle such as `"search_result_id": "sr_1"`. The agent passes `search_result_id` back to `bit_add_torrent`, which resolves the real download URL internally without ever exposing credentials to the LLM context.
