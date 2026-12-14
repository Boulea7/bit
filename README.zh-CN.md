# bit

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

**`bit`** 是一个基于 **Rust**（edition 2024）与 **React / TypeScript / Tailwind CSS** 构建的 Agent 原生 BitTorrent 客户端、**1:1 主流客户端控制平面**与**单文件内嵌全栈 Web UI**。

编译产出的单个 `bit` 二进制即可一站式提供：
- **内置纯 Rust BitTorrent 引擎**（`librqbit 9.1.0`）：支持会话持久化、fastresume、动态限速、分片位图、Peer 统计，以及真实的 **HTTP 206 Partial Content** 边下边播流媒体能力。
- **全栈内嵌 Web UI**（`bit serve` → `http://127.0.0.1:19090/`）：通过 `rust-embed` 直接编入 Rust 单二进制，1:1 对齐 qBittorrent / VueTorrent 体验（SSE 实时流、全局拖放 `.torrent`、任务右键菜单、快捷键、底部状态栏含真实磁盘剩余空间与 DHT 节点数、分类/标签完整增删改、6 标签检查抽屉含全比例分片地图/SHA-1 分片哈希/Tracker 增删改/Peer 添加封禁/文件批量选跳重命名与内置 HTML5 HTTP 206 流播放器/WebSeeds/限速路径重命名、聚合搜索+qB 搜索插件管理、本地与远端 qB RSS 可视化 CRUD、Profiles/Indexers/智能路由规则可视化管理、种子/磁力元信息解析+PT/BD 审计制种辅种、分标签偏好设置与分级实时日志）。
- **qBittorrent WebAPI v2 全量兼容层（`/api/v2/*`，65+ 端点）**：完整覆盖 `/sync/maindata`、`/sync/torrentPeers`、`/app/*`、`/transfer/*`、`/torrents/*`（同时兼容 v4 与 v5）、`/log/*`、`/rss/*` 与 `/search/*`，可被 Sonarr、Radarr、Lidarr、Autobrr、VueTorrent 与 qbit_manage 直接接入。
- **6 大主流外置客户端 1:1 适配器**：qBittorrent（自动兼容 v4 `pause/resume` 与 v5 `stop/start`）、Transmission（含 409 Session-ID 握手）、Deluge（Web JSON-RPC）、rTorrent（XML-RPC）、rqbit（REST）、aria2（JSON-RPC 2.0）。
- **极简日常 CLI + 全量 1:1 进阶 CLI**：日常操作仅需两个词（`bit ls` / `add` / `get` / `rm` / `find` / `watch` / `serve` / `mcp`），同时覆盖所有细粒度控制，原生支持 `--json`、`--jsonl`、`--fields` 字段投影、`--compact` 上下文压缩与语义化退出码。
- **标准 MCP Server**（支持 `2025-03-26` 与 `2024-11-05`）：同时提供 stdio 与 Streamable HTTP（`/mcp`），收敛为 **18 个核心工具**、**4 个只读资源**与 **4 个工作流 Prompt**。
- **PT / 蓝光原盘（BDMV / BD ISO）强合规护栏**：严禁伪造 PeerID / User-Agent；BEP 27 私有种子默认拦截于非白名单引擎并自动路由至已配置的 PT 白名单客户端；所有输出与日志自动脱敏 Passkey / API Key；搜索与添加通过不透明 `search_result_id` 隔离密钥；删盘与受保护标签强制先预览再确认。

[English](./README.md) | 简体中文

---

## 内置完整调研与架构报告

仓库包含基于 2026 年生态核验的四份深度文档：

1. **[01 — 现有 Agent 友好型 Torrent 生态与痛点调研](./docs/research/01-existing-agent-torrent-landscape.md)**：核查现有 MCP Server、CLI 包装层与开源客户端现状，总结 8 大核心缺口。
2. **[02 — 主流 BitTorrent 客户端 1:1 能力矩阵](./docs/research/02-mainstream-clients-capability-matrix.md)**：覆盖 qBittorrent、Transmission、Deluge、rTorrent/ruTorrent、BiglyBT、PicoTorrent、rqbit、aria2、Tixati、μTorrent 的 48 项核心能力对照。
3. **[03 — PT 站与蓝光原盘（BDMV / BD ISO）合规指南](./docs/research/03-pt-and-bd-tracker-compliance-guide.md)**：NexusPHP / UNIT3D / Gazelle 客户端白名单机制、PeerID/UA 校验、`libtorrent 1.2 vs 2.0`、原盘分块阶梯、H&R 规则与硬链接安全辅种。
4. **[04 — `bit` Rust 全栈架构与接口规格书](./docs/research/04-agent-native-architecture-and-spec.md)**：8-crate 工作区结构、统一 `Backend` trait、安全隔离模型、Web UI 与 MCP 规格。

使用指南与配套资源：
- [CLI 命令速查手册](./docs/guides/cli-reference.md)
- [MCP 集成指南](./docs/guides/mcp-integration.md)
- [PT 与蓝光原盘多后端工作流](./docs/guides/pt-workflow.md)
- [Agent Skill（`skills/bit-torrent/SKILL.md`）](./skills/bit-torrent/SKILL.md)
- [配置示例（`examples/config.example.yaml`）](./examples/config.example.yaml)

---

## 快速开始

### 从源码构建（内嵌前端 + Rust 单文件）

需要 Node.js 20+、`pnpm` 以及 Rust 1.85+（edition 2024）。

```bash
git clone https://github.com/Boulea7/bit.git
cd bit

# 编译 React 前端到 web/dist，并打包进单个 Rust 二进制
make build
# 或构建 Release 优化版本：
make build-release
```

### 1. 启动全栈服务（Web UI + 内置 Rust 引擎 + REST/qB 兼容 API + MCP）

```bash
./target/debug/bit serve --listen 127.0.0.1:19090
```

启动后单进程同时提供：
- **内嵌 Web UI**：`http://127.0.0.1:19090/`
- **控制平面 REST & SSE**：`http://127.0.0.1:19090/api/v1/status`
- **HTTP 206 边下边播流**：`http://127.0.0.1:19090/api/v1/stream/native/<hash>/<file_idx>`
- **qBittorrent WebAPI v2 兼容接口**：`http://127.0.0.1:19090/api/v2/app/webapiVersion`
- **MCP Streamable HTTP**：`http://127.0.0.1:19090/mcp`

### 2. 日常极简 CLI

```bash
bit config init                                       # 生成 ~/.config/bit/config.yaml
bit status                                            # 查看全局速率与各后端在线状态
bit ls --json --fields hash,name,progress,state       # 按需投影 JSON 字段，适配 Agent/脚本
bit add "magnet:?xt=urn:btih:..." --category linux    # 智能路由添加（内置 BEP 27 PT 防护）
bit get <hash> --include files,trackers,pieces        # 查看文件、Tracker、分片进度等详情
bit find "Dune 2024" --prefer-resolution 2160p --freeleech
bit watch <hash> --target 1.0 --jsonl                 # 流式追踪下载进度
bit rm <hash> --delete-files --dry-run                # 先预览 H&R 风险与受保护标签
bit rm <hash> --delete-files --confirm                # 确认后删除本地文件
bit stream <hash> 0                                   # 输出 HTTP 206 播放地址
```

### 3. 接入 AI Agent（MCP）

在 Claude Desktop / Cursor / Codex / Antigravity 中配置 stdio（见 `examples/mcp-client-config.json`）：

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

或在运行 `bit serve` 时直接连接 Streamable HTTP：`http://127.0.0.1:19090/mcp`。

---

## 仓库目录结构

```text
bit/
├── Cargo.toml                 # Rust 2024 工作区（8 个 crate）
├── web/                       # React 19 + TypeScript + Tailwind v4 + Vite 6 全栈前端
├── crates/
│   ├── bit-core/              # 1:1 领域模型、Backend trait、Bencode、制种/审计、命名解析、脱敏、配置、PT 护栏
│   ├── bit-engine/            # 内置纯 Rust 引擎（librqbit 9.1.0）+ JSON sidecar 元数据 + 边下边播流
│   ├── bit-adapters/          # qBittorrent v4/v5、Transmission、Deluge、rTorrent、rqbit、aria2、BitRemoteClient
│   ├── bit-discover/          # 聚合搜索（Prowlarr/Torznab/qB/公开站）+ SearchCache 密钥隔离 + RSS 规则引擎
│   ├── bit-router/            # 多后端智能路由、H&R 删除预览、安全硬链接辅种计划
│   ├── bit-mcp/               # MCP 2025-03-26 / 2024-11-05 服务端（18 工具 / 4 资源 / 4 Prompt）
│   ├── bit-server/            # Axum 全栈服务端：内嵌 web/dist + /api/v1 + /api/v2 (qB 兼容) + /mcp
│   └── bit-cli/               # `bit` 命令行入口（极简日常命令 + 全量 1:1 进阶控制）
├── docs/                      # 4 份深度调研与架构报告 + 3 份使用指南
├── skills/bit-torrent/        # Agent Skill（SKILL.md）
└── examples/                  # YAML 配置与 MCP 客户端示例
```

## 不可妥协的 PT 与安全边界

1. **绝不伪造 PeerID / User-Agent**：内置引擎诚实上报 `bit/0.2`。私有种子（`info.private == 1` 或含 Passkey）默认被拦截在非白名单引擎之外，自动路由至已配置的 PT 白名单客户端（qBittorrent / Transmission / Deluge / rTorrent）。
2. **全链路自动脱敏**：URL 参数与路径中的 Passkey、API Key、Basic Auth 凭据与磁力 Tracker 凭据在 CLI、Web UI、REST API、日志和 MCP 返回前全部脱敏；搜索通过服务端短期缓存的不透明 `search_result_id` 传递，避免密钥进入 LLM 上下文。
3. **破坏性操作二次确认**：删盘（`delete_files=true`）、删除带 `hr`/`keep`/`pt-perm` 标签的任务以及修改后端全局偏好，均要求先预览并显式确认。

## 开发与校验

```bash
make web      # 编译 React Web UI 到 web/dist
make check    # cargo fmt --check && cargo clippy -D warnings && cargo test --workspace
```

## 开源协议

MIT
