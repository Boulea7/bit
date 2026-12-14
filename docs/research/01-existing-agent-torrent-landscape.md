# 调研报告一：Agent 友好型 Torrent / MCP / CLI 开源生态现状与空白分析

> 调研基准时间：2026-12-15  
> 数据来源：GitHub 公开仓库实测检索、各客户端官方文档、MCP 生态目录与 PT/BT 社区实践。

## 1. 核心结论

截至 2026 年底，**开源社区尚不存在一款完整的、Agent 原生的全能力 Torrent 客户端**。

现有项目分裂为四条彼此割裂的路线：

1. **单后端 MCP 薄封装**：围绕 qBittorrent 或 Transmission 的 API 包一层 MCP Server，无法独立下载，绝大多数只覆盖基础 CRUD，缺少 PT 合规、Passkey 脱敏、聚合搜索与多实例调度。
2. **纯检索 MCP**：只做公开 BT 站点或聚合器抓取，无法执行下载、做种、限速、文件优先级调整与进度跟踪。
3. **传统/现代 CLI 客户端**：如 `rqbit`、`transmission-remote`、`qbittorrent-cli`、`aria2`。它们面向 Shell 脚本而非 LLM Agent，既没有 MCP 接口，也缺少面向 Token 预算的结构化输出、危险操作保护和资源质量打分。
4. **传统 PT/影视自动化栈**：Prowlarr + Autobrr + qBittorrent + qui + cross-seed + IYUU + MoviePilot。能力强但组件分散、配置门槛高、缺少统一的 Agent 协议入口。

因此，新建一个**内置原生引擎 + 兼容主流 PT 白名单客户端 + 聚合搜索与 RSS + CLI/MCP 双形态**的项目具有明确的技术空白与实用价值。

---

## 2. 现有开源项目盘点（实测数据）

### 2.1 qBittorrent / 单客户端 MCP 封装

| 仓库 | 语言 | Stars | 最近更新 | 定位与主要短板 |
| --- | --- | ---: | --- | --- |
| `pickpppcc/qbittorrent-mcp` | Python | 30 | 2026-12 | 社区星数最高的 qB MCP 封装；强依赖外部 qB 实例，无本地引擎，无搜索聚合与多客户端路由 |
| `nicholaswilde/qbittorrent-mcp-rs` | Rust | 15 | 2026-12 | 支持 stdio/HTTP 及 Lazy Mode 省 Token；仅限 qB 单后端，无本地下载与 PT 审计能力 |
| `arr-mcps/qbittorrent-mcp` | Python | 4 | 2026-12 | 适配 qB v5 WebAPI v2（含 RSS/搜索插件）；仍是纯代理层，无多后端与跨站聚合 |
| `yjl9903/nqbtc` | TypeScript | 3 | 2026-09 | qB WebUI API 绑定 + CLI + MCP；仅绑定 qB，缺少原生引擎和 PT 安全护栏 |
| `Knuckles-Team/qbittorrent-agent` | Python | 1 | 2026-11 | 基于 Pydantic Graph 的 qB Agent；偏框架绑定，不是通用 CLI/客户端 |
| `philogicae/transmission-mcp` | Python | 6 | 2026-10 | Transmission RPC 封装；功能止步于 Transmission 本身 |
| `rollecode/transmission-mcp` | Python | 0 | 2026-10 | 完整覆盖 Transmission RPC；无搜索、无 CLI、无多后端 |
| `sandymac/deluge-torrent-mcp` | Rust | 2 | 2026-11 | 早期 Deluge MCP，处于完善阶段 |

### 2.2 种子检索类 / 混合类 MCP

| 仓库 | 语言 | Stars | 最近更新 | 定位与主要短板 |
| --- | --- | ---: | --- | --- |
| `torrentclaw/torrentclaw-mcp` | TypeScript | 19 | 2026-12 | 依赖 TorrentClaw 外部聚合服务，只搜索不下载，不支持私有 PT/Torznab |
| `philogicae/torrent-search-mcp` | Python | — | 2026 | 抓公开站（TPB/1337x/Nyaa/YTS 等）去重返回磁力；不包含下载器管理 |
| `kengbailey/torrent-mcp` | Python | 4 | 2026-11 | 结合 Jackett + Transmission/qB；早期实验项目，能力覆盖浅，无原生引擎、无 RSS/PT 审计 |
| `figs999/TorrentialMCP` | TypeScript | 0 | 2026-07 | 尝试做本地搜索+下载+做种 MCP；早期原型，不具备 PT 白名单兼容方案 |
| `dengluliang/nas-torrent-mcp` | Python | 0 | 2026-06 | 面向影视网页磁力嗅探；垂直场景工具，非通用 Torrent 客户端 |
| `katbyte/prowlarr-mcp` / `rollecode/prowlarr-mcp` | Go / Python | 0-1 | 2026-10 | 仅操作 Prowlarr 索引器，不含下载执行与做种管理 |

### 2.3 CLI 工具与现代 Headless 客户端

| 项目 | 语言 | Stars | 定位与局限 |
| --- | --- | ---: | --- |
| `ikatson/rqbit` | Rust | 高活跃 | 现代 Rust 引擎 + REST API + HTTP 流式播放，支持 BEP 27；但**不在主流 PT 站白名单内**，无 MCP，无搜索/RSS/qB 生态对接 |
| `fedarovich/qbittorrent-cli` | C# | 372 | 功能较全的 qB CLI；面向人工脚本，无 MCP，无原生引擎，无多客户端统一抽象 |
| `ludviglundgren/qbittorrent-cli` | Go | 295 | Autobrr 生态常用的 Go 版 qB CLI；专注 qB 单端导入/列表，不覆盖搜索/MCP/多后端 |
| `LECOQQ/qbit-ops` | Python | 17 | 强调防误删 Seedbox 的 qB CLI/TUI；聚焦安全运维，非全功能 Agent 平台 |
| `transmission-remote` / `deluge-console` | C / Python | 内置 | 官方配套 CLI；输出非结构化 JSON，且与各自后端强绑定 |

---

## 3. 八大结构性空白（Gap Analysis）

对比“对人类和 AI Agent 都友好、对齐 qBittorrent、兼容 PT/BD 站”的目标，现有方案存在八个核心缺口：

### 空白 1：独立引擎与 PT 白名单的“二选一悖论”
- 只写 MCP 封装（如 `qbittorrent-mcp`）导致开箱门槛高：用户只想让 Agent 顺手下载一个公开 Linux ISO 或开源数据集，还得先装并配置 qBittorrent。
- 只写全新自研 BT 引擎（如 `rqbit`、`btget`、自研 Go/Node 客户端）则无法在严格 PT 站（PTP、HDBits、BeyondHD、M-Team、CHD、TTG 等）使用——**新 PeerID/User-Agent 不在白名单里会被直接拒连甚至封号，而伪造白名单客户端指纹属于作弊红线**。
- **正确解法**：双模架构。内置原生引擎负责公网 BT/自建私有群/流式预览，同时默认开启 **BEP 27 私有种子守卫**，检测 `info.private == 1` 后拒绝直接用未白名单引擎连接 PT 站，自动路由到已接入的白名单后端（qBittorrent / Transmission / Deluge / rTorrent）。

### 空白 2：缺少完整的 qBittorrent v5 能力对齐
- 多数第三方封装仍停留在 qBittorrent v4 的 `/torrents/pause` 与 `/torrents/resume` 接口，在 qBittorrent v5.0+（改为 `/torrents/stop` 与 `/torrents/start`）直接报错，且未适配 v5.2+ 的 Bearer API Key 认证。
- 大量关键日常能力被省略：单文件优先级（选集/剔除花絮）、顺序下载与首尾分片优先、分类与标签管理、自动种子管理（Auto-TMM）、分享率与做种时长上限、队列调度、重新校验与强制汇报、RSS 订阅与自动下载规则、应用首选项与日志读取。

### 空白 3：Passkey 与凭据泄露风险
- PT 站的 Tracker Announce URL 直接内嵌用户 Passkey（例如 `?passkey=32位十六进制` 或 `/announce/<key>`）。
- 几乎所有现有 CLI 和 MCP 都会把原始 Tracker URL 直接返回给 LLM 上下文，导致用户 PT 账号凭证进入对话日志、远程模型推理记录甚至审计快照。
- **Agent 原生客户端必须默认在出口层做强制 Passkey / API Key / Cookie 脱敏**。

### 空白 4：资源发现到下载执行断层
- 用户的真实诉求是“一站式搜集种子资源、选最优版本、下载并跟踪进度”。
- 现有工具把 Prowlarr/Jackett 搜索、影视发行命名解析（2160p/BDMV/REMUX/DoVi/Atmos/官组）、免费/H&R 判断和下载器入队拆在三四个工具里，Agent 只能反复拼装非结构化文本。

### 空白 5：面向 LLM 的上下文效率极低
- 许多 MCP 直接按 REST Endpoint 1:1 生成 60–120 个 Tool，光工具定义就消耗数千至上万 Token。
- `torrents/info`、`peers`、`files` 默认返回全量字段，遇到大保种库（上千种子、BDMV 数百个 `.m2ts` 文件）直接撑爆上下文窗口。
- 缺少 `--fields` 字段裁剪、`--compact` 摘要视图、分页限制以及阻塞/流式 `watch` 机制，迫使 Agent 在循环中不断轮询烧 Token。

### 空白 6：缺少 PT/BD 专项合规校验与发布辅助
- 蓝光原盘（BDMV/BD ISO）与 PT 辅种涉及大量硬约束：分片大小（16 MiB / 32 MiB）、`BDMV` 与 `CERTIFICATE` 目录完整性、禁止夹带 `.DS_Store`/`Thumbs.db`、v1/v2/hybrid 兼容性、跨站辅种硬链接前的分片边界与完成度校验。
- 现有 CLI/MCP 均不提供离线 `.torrent` 体检（Audit）与合规制种（`mktorrent`）能力。

### 空白 7：缺少危险操作护栏
- Agent 误解指令后直接调用 `delete(deleteFiles=true)` 删掉几百 GB 原盘或正在保种的 H&R 任务，后果不可逆。
- 需要内建 `dry_run` 预览、受保护标签/H&R 提示以及显式确认参数（`confirm=true`）。

### 空白 8：单实例假设脱离真实玩家环境
- 资深 BT/PT 玩家通常同时维护多个客户端：例如 SSD 刷流机跑 Deluge 或 qBittorrent，大容量 NAS 跑 Transmission 或 rTorrent 长线保种，本机临时下载公网资源用轻量引擎。
- 现有 MCP 往往硬编码单一 `QBITTORRENT_URL`，无法按规则路由或聚合查看全局状态。

---

## 4. 机会总结

构建 `bit` 的核心价值不是再写一个“qBittorrent 壳”，而是打造**统一协议层的 Agent 原生 BitTorrent 平台**：

- **开箱即用**：单二进制自带真实 BT 引擎，零外部依赖即可跑公网 BT 与流式预览。
- **PT/BD 零封号风险**：严格遵循白名单现实，用统一接口纳管 qBittorrent / Transmission / Deluge / rTorrent / rqbit / aria2，绝不伪造 PeerID/UA。
- **一站式闭环**：聚合搜索（Torznab/Prowlarr/Jackett + 公开源 + qB 插件）→ 版本质量解析评分 → 智能路由入队 → 进度流式监控 → 分类/标签/分享率/RSS 自动化。
- **CLI + MCP 一等公民**：同一内核同时提供人类可读/JSON 可编程 CLI、精简高密度的 MCP Server（stdio + Streamable HTTP）以及开箱即用的 Agent Skill。
