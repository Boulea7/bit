# bit

[English README](README.md)

**面向人类与 AI Agent 的全能力 BitTorrent 客户端、多后端控制面、CLI 与 MCP Server（Go 单二进制实现）。**

`bit` 解决当前 BitTorrent 与 Agent 生态的核心矛盾：
- 纯自研命令行引擎开箱即用，但在严格 PT / 蓝光原盘（BD）站因不在客户端白名单内会被拒连甚至封号；
- 现有单后端 MCP 封装强依赖外部 qBittorrent/Transmission，且普遍缺少搜索聚合、影视画质解析、Passkey 脱敏、qB v5 完整对齐与多实例路由。

`bit` 采用**双模架构**：内置基于 `anacrolix/torrent` 的纯 Go 原生引擎（公网 BT 开箱即用 + HTTP Range 边下边播），同时完整适配 **qBittorrent（v4/v5）、Transmission、Deluge、rTorrent、rqbit、aria2** 六大守护进程，并对外暴露统一的 Agent 友好 CLI 与高密度 MCP Server。

---

## 核心特性

### 1. 双模引擎与智能路由
- **内置原生 BT 引擎（`bit daemon`）**：零外部依赖即可跑公网 BT / 磁力链接 / 开源数据集，支持持久化断点续传、单文件优先级、顺序下载与首尾分片优先、全局与单任务限速、分享率/时长上限、以及原生 HTTP Range 边下边播。
- **六大外部客户端全量适配**：
  - **qBittorrent WebUI API v2（100% 核心能力对齐）**：自动探测 WebAPI 版本，无缝兼容 v4（`pause/resume`）与 v5（`stop/start`）及 v5.2 Bearer Token；支持任务全生命周期、单文件优先级、Tracker/Peer/分片检查、队列调度、全局与单任务限速、分享率/时长限制、顺序下载、首尾分片、强制开始、超级做种、Auto-TMM、分类与标签、RSS 订阅与规则、内置搜索插件、偏好设置与日志读取。
  - **Transmission RPC**：完整支持 409 `X-Transmission-Session-Id` 握手、标签、限速、队列、校验、汇报、移动与重命名。
  - **Deluge Web JSON-RPC**：Cookie 认证、Label 分类、队列、限速、单文件优先级、移动与校验。
  - **rTorrent XML-RPC**：`d.multicall2` / `f.multicall` / `t.multicall` 批量拉取、`load.raw_start`、分类与全局限速。
  - **rqbit HTTP REST API**：文件选择与原生 HTTP 流式播放 URL。
  - **aria2 JSON-RPC 2.0**：Secret Token 认证、任务聚合与限速控制。

### 2. PT 站与蓝光原盘（BDMV / BD ISO）合规防封护栏
- **BEP 27 私有种子守卫（`ptguard`）**：解析 `.torrent` 自动识别 `info.private == 1` 与内嵌 Passkey。**默认阻断私有种子进入非白名单引擎（`native` / `rqbit` / `aria2`）**，并按规则自动路由至白名单客户端（`qbittorrent` / `transmission` / `deluge` / `rtorrent`）。**绝不伪造 PeerID / User-Agent**。
- **全链路 Passkey 与凭据自动脱敏**：所有 CLI 输出、MCP 工具返回、搜索结果、错误与日志自动遮蔽 Tracker Passkey、Prowlarr/Jackett API Key 与基础认证凭据，防止泄露进 LLM 对话上下文。
- **离线种子体检、合规制种与辅种规划**：
  - `bit meta inspect`：解析 v1 / v2 / hybrid `.torrent` 与 Magnet。
  - `bit meta create`：纯 Go 流式制种，内置 PT/BD 分片大小阶梯（BD25/50 用 16 MiB，BD66/100+ 用 32 MiB），自动剔除 `.DS_Store` / `Thumbs.db` 等垃圾文件。
  - `bit meta audit`：一站式检查 BEP 27 私有标记、v2 兼容性、分片合规性、`BDMV`/`CERTIFICATE` 目录完整性与内嵌 Passkey 提醒。
  - `bit cross-seed plan`：扫描已完成种子，拦截未满 100% 任务（防止不同分片边界硬链接写坏数据），输出安全硬链接辅种步骤。
- **危险操作确认门控**：`bit remove` 与 `bit_remove_torrents` 支持 `--dry-run` 预演，自动标记带 `hr` / `keep` / `pt-perm` 保护标签或低分享率私有任务，要求显式 `--confirm` / `confirm=true` 方可执行删除。

### 3. 一站式资源搜集、质量打分与 RSS 自动化
- 并发聚合 **Prowlarr**、**Torznab / Jackett**、**qBittorrent 内置搜索插件**、**TorrentCSV**、**Bitmagnet** 与 **Nyaa**，按 InfoHash 自动去重。
- 内置影视与蓝光发行名解析器（`2160p/1080p`、`BDMV/BD-ISO/REMUX/BluRay/WEB-DL`、`HEVC/AV1/AVC`、`DoVi/HDR10+`、`TrueHD Atmos/DTS-HD MA`、官组、季集、Freeleech 促销与做种健康度打分）。
- **MCP 秘密隔离检索入队**：`bit_search` 返回脱敏 URL 和不透明句柄 `search_result_id`，Agent 传回 `bit_add_torrent` 即可安全下载私有索引器结果，全程不暴露 API Key 或 Passkey。
- 本地 qBittorrent 兼容 **RSS 自动下载规则引擎**（支持正则、集数区间、大小范围、Freeleech 过滤、`--dry-run` 试运行与历史去重），同时支持管理远端 qBittorrent RSS。

### 4. Agent 原生交互（CLI + MCP + Skill）
- **CLI**：原生支持 `--json`、`--jsonl`、`--fields` 字段裁剪、`--compact` 紧凑视图、`-q` 静默输出、语义化退出码与流式 `bit watch`（避免 Agent 高频轮询浪费 Token）。
- **MCP Server（`bit mcp`）**：提供 **17 个高内聚 Tool + 4 个 Resource + 4 个 Prompt**，完整支持 **stdio** 与 **Streamable HTTP** 传输。
- **开箱即用 Agent Skill**：见 [`skills/bit-torrent/SKILL.md`](skills/bit-torrent/SKILL.md)。

---

## 调研与架构报告

仓库内完整沉淀了四份基于实测数据的深度分析报告：

1. [调研报告一：Agent 友好型 Torrent / MCP / CLI 开源生态现状与空白分析](docs/research/01-existing-agent-torrent-landscape.md)
2. [调研报告二：主流 BitTorrent 客户端与核心能力全景矩阵](docs/research/02-mainstream-clients-capability-matrix.md)
3. [调研报告三：PT 站与蓝光原盘（BD）站客户端白名单、协议合规与运维指南](docs/research/03-pt-and-bd-tracker-compliance-guide.md)
4. [调研报告四：`bit` Agent 原生 Torrent 客户端架构与设计规范](docs/research/04-agent-native-architecture-and-spec.md)

使用指南与示例：
- [CLI 命令参考](docs/guides/cli-reference.md)
- [MCP 接入指南](docs/guides/mcp-integration.md)
- [PT 与蓝光原盘多后端工作流](docs/guides/pt-workflow.md)
- [多后端配置示例](examples/config.example.yaml) / [MCP 客户端配置示例](examples/mcp-client-config.json)

---

## 快速安装与上手

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./bin/bit version
```

### 零依赖公网 BT 下载与边下边播

```bash
# 终端 1：启动内置原生引擎与本地控制面
./bin/bit daemon

# 终端 2：添加任务、查看紧凑进度、流式监听或获取 HTTP 边下边播地址
./bin/bit add "magnet:?xt=urn:btih:..." --sequential
./bin/bit list --compact
./bin/bit watch <hash> --jsonl --until-complete
./bin/bit stream <hash> --file 0
```

### 多后端 PT / BD 与聚合检索

```bash
./bin/bit config init
./bin/bit doctor
./bin/bit whitelist
./bin/bit search "Dune 2024" --prefer-res 2160p --prefer-source REMUX --freeleech
./bin/bit meta audit /path/to/Movie.2160p.UHD.BDMV
```

### 接入 AI Agent（MCP）

```bash
# Stdio（Claude Code / Codex / Cursor / Antigravity）
bit mcp --transport stdio

# Streamable HTTP（或随 daemon 一起启动）
bit daemon --with-mcp --mcp-addr 127.0.0.1:19091
```

---

## 验证与测试

```bash
make check   # gofmt + go vet + go test -race ./...
```

---

## License

[MIT](LICENSE)
