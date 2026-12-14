# 调研报告四：`bit` Agent 原生 Torrent 客户端架构与设计规范

> 目标：定义一款对 AI Agent 和人类同等友好、单二进制、兼顾“开箱即用原生引擎”与“PT/BD 零封号多后端纳管”的 Torrent 控制平面与协议规范。

## 1. 设计原则

1. **双模无妥协（Native Engine + PT-Whitelisted Backends）**  
   - 内置纯 Go BitTorrent 引擎（基于 `anacrolix/torrent`），让公网 BT、开源镜像、数据集和 HTTP 边下边播真正零外部依赖开箱即用。
   - 原生对接六大主流守护进程（qBittorrent v4/v5、Transmission、Deluge、rTorrent、rqbit、aria2），把 PT/BD 任务无缝交给白名单客户端执行，绝不伪造 PeerID/User-Agent。
2. **协议级安全默认开启（Safe by Default）**  
   - **BEP 27 防封守卫**：阻止私有种子误入非白名单引擎。
   - **Passkey / Secret 脱敏**：所有输出通道默认脱敏，LLM 永远看不到裸 Passkey。
   - **破坏性操作门控**：删除本地文件、关闭后台、覆盖全局配置必须支持 `dry_run` 且默认要求显式确认（`--confirm` / `confirm=true`）。
3. **Token 高效与确定性输出（Agent-First Ergonomics）**  
   - CLI 默认对 TTY 输出简洁表格，对 `--json` / `--jsonl` 输出稳定 Schema，并支持 `--fields` 字段裁剪、`--compact` 紧凑摘要与 `--limit` 分页。
   - 提供阻塞/流式 `bit watch` 事件监听（NDJSON 输出），避免 Agent 轮询空转。
   - MCP Server 采用**高密度领域聚合工具（约 16 个核心 Tool）+ MCP Resources + MCP Prompts**，覆盖 qBittorrent 全量能力的同时将工具定义开销压至最低。
4. **一站式资源闭环（Search → Rank → Route → Track → Automate）**  
   - 统一聚合 Torznab/Prowlarr/Jackett、qBittorrent 内置搜索插件与可配置公开索引源。
   - 内置影视/蓝光发行名解析器（`internal/release`），自动提取分辨率、来源（BDMV/BD ISO/REMUX/BluRay/WEB-DL）、编码、HDR/DoVi、音轨、官组与季集，帮助 Agent 做出高准确率选种决策。

---

## 2. 系统总体架构

```text
+-------------------------------------------------------------------------+
|                       Human & AI Agent Interfaces                       |
|                                                                         |
|   CLI (`bit ...`)          MCP Server (`bit mcp`)       HTTP / SSE API  |
|   - Human Table / TTY      - stdio (Claude/Codex/AGY)   - Unix Socket   |
|   - --json / --jsonl       - Streamable HTTP (/mcp)     - Localhost API |
|   - --fields / --compact   - Tools / Resources / Prompts- HTTP Stream   |
+------------------------------------+------------------------------------+
                                     |
+------------------------------------v------------------------------------+
|                      bit Unified Control Plane                          |
|                                                                         |
|  +------------------+  +-------------------+  +----------------------+  |
|  | Discovery & Rank |  | Routing & PTGuard |  | Metadata & Audit     |  |
|  | - Torznab/Prowl. |  | - BEP 27 Guard    |  | - Pure Go Bencode    |  |
|  | - Public Sources |  | - Whitelist DB    |  | - v1/v2/Hybrid Parse |  |
|  | - qB Search Plug |  | - Profile Router  |  | - mktorrent Creator  |  |
|  | - Release Parser |  | - Passkey Redact  |  | - PT/BD Auditor      |  |
|  | - RSS Auto-DL    |  | - Cross-Seed Plan |  | - Magnet Builder     |  |
|  +------------------+  +-------------------+  +----------------------+  |
+------------------------------------+------------------------------------+
                                     |
           +-------------------------+-------------------------+
           |                                                   |
+----------v----------+                             +----------v----------+
| Built-in Native BT  |                             |  External Adapters  |
| (`bit daemon`)      |                             |  (PT-Whitelisted)   |
| - anacrolix/torrent |                             | - qBittorrent v4/v5 |
| - Persistent Store  |                             | - Transmission RPC  |
| - Rate Limiters     |                             | - Deluge Web RPC    |
| - File Priority     |                             | - rTorrent XML-RPC  |
| - Seq / First-Last  |                             | - rqbit REST API    |
| - HTTP Range Stream |                             | - aria2 JSON-RPC    |
+---------------------+                             +---------------------+
```

---

## 3. 核心抽象模型

### 3.1 统一后端接口 (`internal/core`)

所有后端（包括原生引擎与六大适配器）统一实现核心 `Backend` 接口，并声明结构化 `Capabilities` 能力表，让 Agent 无需猜测某后端是否支持某功能：

- **必选核心能力**：`Name`, `Kind`, `Capabilities`, `Ping`, `ListTorrents`, `GetTorrent`, `AddTorrent`, `StartTorrents`, `StopTorrents`, `RemoveTorrents`, `RecheckTorrents`, `ReannounceTorrents`, `GetFiles`, `SetFilePriority`, `GetTrackers`, `GetPeers`, `GetTransferStats`
- **高级管理能力（按能力声明优雅降级返回 `ErrUnsupported`）**：
  - `AddTrackers` / `EditTracker` / `RemoveTrackers`
  - `SetLocation` / `RenameTorrent` / `RenameFile`
  - `SetQueuePriority` (`top`, `bottom`, `up`, `down`)
  - `SetTorrentLimits` (download/upload limit, ratio limit, seeding time limit)
  - `SetTorrentFlags` (sequential, first-last piece prio, force-start, super-seeding, auto-tmm)
  - `GetPieceStates`
  - `ListCategories` / `CreateCategory` / `EditCategory` / `RemoveCategories` / `SetCategory`
  - `ListTags` / `CreateTags` / `DeleteTags` / `AddTags` / `RemoveTags`
  - `SetGlobalLimits` / `ToggleAltSpeed` / `BanPeers`
  - `GetPreferences` / `SetPreferences` / `GetLogs`
  - `RSS`（远端 qBittorrent RSS 或 `bit` 本地 RSS 引擎）
  - `Search`（远端 qBittorrent 搜索插件或 `bit` 聚合检索器）
  - `StreamURL`（原生引擎 / `rqbit` HTTP Range 边下边播地址）

### 3.2 智能路由策略 (`internal/router`)

当用户或 Agent 执行 `bit add <source>` 且未强制指定 `--profile` 时，路由器按顺序评估：

1. 解析输入元数据（本地 `.torrent` 文件、远端 `.torrent` URL 或 Magnet URI）。
2. 检查显式配置的 `routing.rules`（按 `private: true/false`、Tracker 域名正则、`is_bdmv`、`min_size_bytes`、分类/标签匹配）。
3. 若判定为 **私有种子（`private == 1`）**：
   - 自动选择第一个已配置且处于 PT 白名单的后端（优先顺序：`qbittorrent` → `transmission` → `deluge` → `rtorrent`）。
   - 若用户明确指定了非白名单 Profile（如 `native` / `rqbit` / `aria2`），`ptguard` 返回 `ErrPTBlocked` 解释封号风险，除非显式传入 `--allow-private-native`。
4. 若判定为 **公网种子**：路由至 `default_profile`（默认可为内置 `native` 或首选 `qbittorrent`）。

---

## 4. MCP Server 精简高密度工具集设计

借鉴上下文工程最佳实践，避免暴露 70+ 碎片工具消耗 LLM 上下文，`bit mcp` 将全量能力组织为 **17 个高内聚 Tool + 5 个 Resource + 4 个 Prompt**：

| 分类 | MCP Tool 名称 | 覆盖能力 | 安全注解 |
| --- | --- | --- | --- |
| 总览 | `bit_status` | 全局速率、各 Profile 连通状态、配额、备用限速与统计摘要 | `readOnlyHint: true` |
| 列表 | `bit_list_torrents` | 跨/单 Profile 列表，支持状态/分类/标签/关键字过滤、排序、分页与紧凑视图 | `readOnlyHint: true` |
| 详情 | `bit_inspect_torrent` | 聚合返回任务属性 + 可选 `include: [files, trackers, peers, pieces]`（自动脱敏 Passkey） | `readOnlyHint: true` |
| 添加 | `bit_add_torrent` | 添加 Magnet / URL / `.torrent`（含自动路由、PT 防封校验、保存路径、分类、标签、限速、顺序下载、暂停添加） | `destructiveHint: false` |
| 控制 | `bit_control_torrents` | 批量状态控制：`start`, `stop`, `recheck`, `reannounce`, `force_start`, `super_seeding`, `sequential`, `first_last`, `auto_tmm`, `queue_top/up/down/bottom` | `idempotentHint: true` |
| 移除 | `bit_remove_torrents` | 删除任务（支持 `delete_files`、`dry_run` 预览与 `confirm` 强制门控，保护 H&R/受保护标签） | `destructiveHint: true` |
| 文件 | `bit_manage_files` | 调整单文件优先级（skip/normal/high/max）、重命名种子或文件、移动存储路径 | `destructiveHint: false` |
| 分类标签 | `bit_manage_taxonomy` | 分类增删改查、分配分类；标签增删查、批量打标/去标 | `idempotentHint: true` |
| 限速配置 | `bit_manage_limits_and_prefs` | 全局限速、备用限速切换、单任务限速、分享率/做种时长上限、读写应用偏好、读取日志 | `destructiveHint: false` |
| 资源发现 | `bit_search` | 聚合检索 Torznab/Prowlarr/公开源/qB 插件，自动解析画质/BDMV/HDR/音轨并按质量与做种数排序 | `readOnlyHint: true` |
| RSS 自动化 | `bit_manage_rss` | 订阅源增删查与拉取、自动下载规则增删查与试运行（dry-run 匹配预览） | `destructiveHint: false` |
| 种子元数据 | `bit_inspect_or_audit_meta` | 解析本地 `.torrent`/Magnet，执行 PT/BD 合规体检（分片/BDMV/私有标记/垃圾文件） | `readOnlyHint: true` |
| 制种 | `bit_create_torrent` | 从本地目录/文件生成合规 `.torrent`（自动分片阶梯、private/source 标记、多 Tracker） | `destructiveHint: false` |
| 辅种规划 | `bit_plan_cross_seed` | 扫描已 100% 完成的种子，输出安全硬链接辅种计划与风险检查 | `readOnlyHint: true` |
| 白名单参考 | `bit_pt_whitelist` | 查询主流 PT 客户端合规状态、PeerID/UA 特征与 libtorrent 调优建议 | `readOnlyHint: true` |
| Profile | `bit_profiles` | 查看已配置的后端 Profile、能力矩阵、路由规则与健康检查（`doctor`） | `readOnlyHint: true` |
| 流式监听 | `bit_wait_progress` | 设定超时等待单个任务达到目标进度/完成状态（减少 Agent 频繁轮询） | `readOnlyHint: true` |

---

## 5. 技术选型结论

选用 **Go 1.27** 作为实现语言：
- **单二进制、毫秒级启动**：Agent 频繁调用 CLI 或拉起 MCP stdio 子进程无任何解释器冷启动延迟。
- **纯 Go 原生引擎**：`github.com/anacrolix/torrent` 经过长期生产验证，原生支持 DHT/PEX/UTP/BEP 9/BEP 27、文件级优先级与顺序流式读取。
- **跨平台零依赖分发**：一套代码可编译至 macOS (Apple Silicon / Intel)、Linux (NAS / Seedbox / Docker) 与 Windows。
- **高并发友好**：Goroutine 天然适配多索引器并发搜索、多后端聚合查询、本地 Daemon 守护与 SSE/NDJSON 实时进度推送。
