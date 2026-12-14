# 调研报告二：主流 BitTorrent 客户端与核心能力全景矩阵

> 目标：系统拆解 qBittorrent、Transmission、Deluge、rTorrent、rqbit、aria2、BiglyBT、PicoTorrent、μTorrent 与 BitComet 的底层引擎、控制协议、能力覆盖与 PT/BD 场景表现，建立 `bit` 的能力对齐基准。

## 1. 主流客户端架构总览

| 客户端 | 底层引擎 | 编程语言 | 典型部署形态 | 远程控制协议 | PT 白名单地位 | 核心优势 | 核心短板 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **qBittorrent** (`nox`) | `libtorrent-rasterbar` (1.2 / 2.0) | C++ / Qt | 桌面 / 无头守护进程 / Docker | WebUI REST API v2 (Cookie / v5.2 Bearer) | **绝对主力（几乎全站白名单）** | 功能最均衡、WebAPI 最全、搜索插件/RSS/Auto-TMM/*arr 生态最强 | libtorrent 2.0 `mmap` 内存管理坑多；单实例上万种时 WebUI 响应变慢 |
| **Transmission** | `libtransmission` | C / C++ | NAS / Seedbox / 路由器守护进程 | JSON-RPC (`X-Transmission-Session-Id`) | **极广（几乎全站白名单）** | 极低内存占用、长线保种稳、自带 `transmission-remote` | 无原生 RSS/搜索插件、队列/流控和分类管理较简陋 |
| **Deluge** | `libtorrent-rasterbar` | Python + C++ | 严格分离 `deluged` + Web/GTK/CLI | JSON-RPC (Web) + 自有 RPC (`deluge-console`) | **极广（刷流首选之一）** | 配合 `ltconfig` 可深度调优底层参数，爆发抢流能力强、插件化 | 种子数超过数千后 Python 层性能衰减，UI 偶发卡顿 |
| **rTorrent / ruTorrent** | `libTorrent` (rakshasa) | C++ | 终端 / Seedbox 后台 + Web 前端 | XML-RPC (SCGI / HTTP) | **极广（老牌大户标配）** | 极低开销承载数千至上万保种任务、抢流与长保兼顾 | 配置门槛高（`.rtorrent.rc`）、XML-RPC 接口陈旧 |
| **rqbit** | `librqbit` | Rust | 单二进制 CLI / Daemon / WebUI | 现代 HTTP REST API | **极少被白名单收录** | 零依赖单二进制、内存安全、原生顺序下载与 HTTP/UPnP 边下边播、支持 BEP 27 | 缺少 RSS/搜索/高级限速调度，未进入主流 PT 白名单 |
| **aria2** | 自研多协议引擎 | C++ | CLI / 后台守护进程 | JSON-RPC 2.0 (Secret Token) | **大量 PT 站封禁或受限** | 支持 HTTP/HTTPS/FTP/SFTP/Metalink/BT 一体化 | BT 做种统计、Tracker 管理、分类标签、队列控制远弱于专用客户端 |
| **BiglyBT** | 自研 Java 引擎（Vuze 延续） | Java | 桌面 / 插件化 | 插件（XMWebUI / Vuze Remote） | 多数老牌站允许，部分仅限大四家 | 极强高级特性（Swarm Merging、I2P/Tor、高级标签自动化） | Java 内存占用高、无头容器部署体验不如 qB/Tr |
| **PicoTorrent** | `libtorrent-rasterbar` | C++ (Win32) | Windows 轻量桌面 | 无完善内置远程 API | 协议合规但因小众常不在严格白名单 | 原生 Win32 界面极轻 | 仅 Windows，不适合无头与自动化 |
| **μTorrent 2.2.1 / 3.x** | 闭源引擎 | C++ | Windows 桌面 | 旧版 WebUI API | **2.2.1 正被大规模清退；3.x 普遍封禁** | 2.2.1 曾因极致轻快成历史经典 | 2.2.1 停止维护存在已知 RCE 漏洞；3.x 广告与遥测泛滥 |
| **BitComet** | 闭源引擎 | C++ | Windows 桌面 | WebUI | **几乎全网 PT 封禁** | 公网 BT 长效种子（LT-Seeding）加速冷门资源 | 长效种子与非标准汇报行为违背 PT 统计规则，极易封号 |

> **关键警示：qBittorrent Enhanced Edition（增强版）**  
> 国内公网 BT 常用的 qBittorrent Enhanced Edition 内置反吸血/自动封禁迅雷等补丁，其 PeerID 前缀与默认握手行为异于官方原版，**被大量 PT 站列入黑名单**。PT 站必须使用官方原版 qBittorrent（或锁定白名单版本的 `qbittorrent-nox`）。

---

## 2. 对齐 qBittorrent 的全功能能力矩阵

以下将主流 Torrent 客户端的核心能力拆为 **10 个能力域、48 项细粒度能力**，对比六大外部后端与 `bit` 原生引擎的支持情况。

图例：`完整` = 原生完整支持；`部分` = 基础能力支持或依赖插件/映射；`扩展` = 由 `bit` 控制面统一补齐；`无` = 后端协议不支持。

### 2.1 生命周期与基础控制

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 原生引擎 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 添加磁力链接（Magnet URI） | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 |
| 添加 `.torrent` 文件 / 远端 URL | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 |
| 启动 / 停止（v5 `start/stop` & v4 `resume/pause`） | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 |
| 强制开始（无视队列限制 Force Start） | 完整 | 部分 | 部分 | 完整 | 无 | 部分 | 完整 |
| 删除任务（仅移除 vs 同时删除本地文件） | 完整 | 完整 | 完整 | 完整 | 完整 | 部分 | 完整 |
| 强制重新校验（Force Recheck / Verify） | 完整 | 完整 | 完整 | 完整 | 无 | 无 | 完整 |
| 强制向 Tracker 汇报（Reannounce） | 完整 | 完整 | 完整 | 完整 | 无 | 无 | 完整 |
| 暂停态添加（先检查/辅种校检） | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 |

### 2.2 文件级与分片级控制

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 原生引擎 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 列出种子内文件与单文件进度 | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 | 完整 |
| 单文件跳过/优先级（0 跳过 / 1 正常 / 6 高 / 7 最高） | 完整 | 完整 | 完整 | 完整 | 部分（仅选/不选） | 部分 | 完整 |
| 顺序下载（Sequential Download） | 完整 | 无 | 完整 | 无 | 完整 | 无 | 完整 |
| 首尾分片优先（First/Last Piece Prio） | 完整 | 无 | 完整 | 无 | 完整 | 无 | 完整 |
| 分片状态（Piece States）与可用性检查 | 完整 | 部分 | 部分 | 部分 | 部分 | 无 | 完整 |
| 移动存储路径（Set Location / Move Data） | 完整 | 完整 | 完整 | 部分 | 无 | 无 | 完整 |
| 重命名种子 / 内部文件 / 内部目录 | 完整 | 部分 | 部分 | 无 | 无 | 无 | 部分 |
| 边下边播 HTTP Range 流式输出 | 无 | 无 | 无 | 无 | 完整 | 无 | 完整 |

### 2.3 Tracker、Peer 与协议安全

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 原生引擎 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 查看 Tracker 列表与状态/错误信息 | 完整 | 完整 | 完整 | 完整 | 部分 | 无 | 完整 |
| 动态增删改 Tracker | 完整 | 完整 | 完整 | 部分 | 无 | 无 | 完整 |
| 查看已连接 Peer（IP/客户端/速度/进度/标志） | 完整 | 完整 | 完整 | 完整 | 部分 | 部分 | 完整 |
| 封禁指定 Peer（Ban Peers） | 完整 | 无 | 无 | 无 | 无 | 无 | 扩展 |
| 超级做种（Super Seeding） | 完整 | 无 | 完整 | 完整 | 无 | 无 | 扩展 |
| BEP 27 Private Flag 严格禁用 DHT/PEX/LSD | 完整 | 完整 | 完整 | 完整 | 完整 | 部分 | 完整 |
| 协议加密（MSE/PE） | 完整 | 完整 | 完整 | 完整 | 部分 | 完整 | 完整 |
| **PT 白名单合规防封守卫（非白名单阻断私有种）** | — | — | — | — | 无 | 无 | **完整（`bit` 核心）** |
| **Passkey / Secret 自动脱敏** | 无 | 无 | 无 | 无 | 无 | 无 | **完整（`bit` 核心）** |

### 2.4 速度、队列与分享率调度

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 原生引擎 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 全局上传/下载限速 | 完整 | 完整 | 完整 | 完整 | 无 | 完整 | 完整 |
| 备用限速模式切换（Alt Speed / 定时限速） | 完整 | 完整 | 部分 | 部分 | 无 | 无 | 完整 |
| 单任务上传/下载限速 | 完整 | 完整 | 完整 | 完整 | 无 | 完整 | 完整 |
| 分享率上限与做种时长上限（Ratio / Seeding Time） | 完整 | 完整 | 完整 | 部分 | 无 | 部分 | 完整 |
| 队列优先级调整（置顶/上移/下移/置底） | 完整 | 完整 | 完整 | 无 | 无 | 部分 | 完整 |

### 2.5 组织管理：分类、标签与自动化目录

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 原生引擎 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 分类（Category）及关联保存路径 | 完整 | 无（映射到标签） | 部分（Label 插件） | 部分（`d.custom1`） | 扩展 | 扩展 | 完整 |
| 多标签（Tags）增删查与按标签过滤 | 完整 | 完整（v3+ Labels） | 部分 | 部分 | 扩展 | 扩展 | 完整 |
| 自动种子管理（Auto-TMM） | 完整 | 无 | 部分 | 部分 | 无 | 无 | 完整 |
| 内容布局控制（Original / Subfolder / NoSubfolder） | 完整 | 无 | 无 | 无 | 无 | 无 | 部分 |

### 2.6 资源发现、RSS 与跨站辅种

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 控制面 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 聚合检索（Torznab / Prowlarr / Jackett + 公开源） | 仅内置插件 | 无 | 无 | 无 | 无 | 无 | **完整（跨后端统一）** |
| qBittorrent 内置搜索插件调用 | 完整 | 无 | 无 | 无 | 无 | 无 | **完整（透传+合并）** |
| 影视/蓝光发行名解析与智能打分排序 | 无 | 无 | 无 | 无 | 无 | 无 | **完整（`internal/release`）** |
| RSS 订阅拉取与自动下载规则（正则/集数/大小/Free） | 完整 | 无 | 插件（YaRSS2） | 插件（ruTorrent） | 无 | 无 | **完整（本地引擎+qB 代理）** |
| 跨站辅种预检（硬链接安全/分片差异检测） | 无 | 无 | 无 | 无 | 无 | 无 | **完整（`cross-seed` 预检）** |

### 2.7 制种、体检与系统运维

| 能力项 | qBittorrent | Transmission | Deluge | rTorrent | rqbit | aria2 | `bit` 核心 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 解析 `.torrent` 与 Magnet 元数据（v1/v2/hybrid） | 桌面端 | CLI | 桌面端 | 无 | 部分 | 无 | **完整（`bit meta inspect`）** |
| 创建规范 `.torrent`（PT 私有标记/Source/自动分片） | 桌面端 | CLI | 桌面端 | 无 | 无 | 无 | **完整（`bit meta create`）** |
| PT/BD 种子体检（BDMV 结构/垃圾文件/分片合规） | 无 | 无 | 无 | 无 | 无 | 无 | **完整（`bit meta audit`）** |
| 全局配置读写（Preferences / Session Settings） | 完整 | 完整 | 完整 | 部分 | 无 | 完整 | 完整 |
| 主日志与 Peer 日志读取 | 完整 | 无 | 无 | 无 | 无 | 无 | 完整 |
| 多客户端实例统一管理与智能路由 | 无（需 `qui`） | 无 | 无 | 无 | 无 | 无 | **完整（`internal/router`）** |
| Agent 原生接口（JSON CLI + MCP + Event Watch） | 仅第三方封装 | 仅第三方封装 | 仅第三方封装 | 仅第三方封装 | 无 | 无 | **完整（一等公民）** |

---

## 3. 六大外部协议适配技术要点

为了确保 `bit` 在真实环境中零摩擦兼容主流后端，适配层需精确处理各客户端的协议细节：

1. **qBittorrent WebUI API v2（最高优先级，全量对齐）**
   - 认证：支持 Cookie Session（`POST /api/v2/auth/login` 获取 `SID`，失效自动重登）与 qBittorrent v5.2+ 的 `Authorization: Bearer <token>`。
   - **v4 与 v5 破坏性变更兼容**：启动时探测 `/api/v2/app/webApiVersion`（WebAPI >= `2.11.0` 即 qB v5.0+），自动在 `/torrents/stop`+`/torrents/start`（v5+）与 `/torrents/pause`+`/torrents/resume`（v4.x）间无缝切换，并对 `stoppedDL`/`stoppedUP` 与 `pausedDL`/`pausedUP` 状态名归一化。
   - 参数约定：多哈希使用 `|` 分隔（`hashes=h1|h2` 或 `all`），状态变更全走 `POST` 表单或 multipart 上传 `.torrent`。
2. **Transmission RPC**
   - 单一入口 `/transmission/rpc`（JSON-RPC）。首次请求必定返回 `409 Conflict` 并附带 `X-Transmission-Session-Id` 请求头，客户端需缓存并在 409 时自动重试一次。
   - 精确映射状态码（`0=stopped`, `1=check_wait`, `2=checking`, `3=download_wait`, `4=downloading`, `5=seed_wait`, `6=seeding`）与 `files`/`fileStats`/`wanted`/`priority`。
3. **Deluge Web JSON-RPC**
   - 入口 `/json`，通过 `auth.login` 获取 Cookie Session，再调用 `web.connected`、`core.get_torrents_status`、`core.add_torrent_magnet`、`core.add_torrent_file`、`core.pause_torrent`、`core.resume_torrent`、`core.remove_torrent`、`core.set_torrent_options`、`label.set_torrent` 等方法。
4. **rTorrent XML-RPC**
   - 使用标准 XML-RPC 编码（支持 HTTP 代理网关，如 nginx/ruTorrent `/RPC2`），通过 `d.multicall2` 批量拉取任务状态、`f.multicall` 拉取文件、`t.multicall` 拉取 Tracker，避免逐条 RPC 造成的延迟放大。
   - 映射 `d.custom1` 为分类/标签，区分 `d.stop` / `d.close` / `d.erase`。
5. **rqbit HTTP REST API**
   - 干净的 RESTful 接口：`GET /torrents`、`GET /torrents/{id}/stats/v1`、`POST /torrents`（magnet 或 `.torrent` body）、`POST /torrents/{id}/pause`、`POST /torrents/{id}/start`、`POST /torrents/{id}/forget`、`POST /torrents/{id}/delete`、`POST /torrents/{id}/update_only_files`，并暴露原生 HTTP 媒体流 URL `/torrents/{id}/stream/{file_idx}`。
6. **aria2 JSON-RPC 2.0**
   - 入口 `/jsonrpc`，在参数数组首位注入 `token:<secret>`；组合 `aria2.tellActive`、`aria2.tellWaiting`、`aria2.tellStopped` 汇聚完整列表，支持 `aria2.addTorrent`（Base64 编码 `.torrent`）与 `aria2.addUri`（Magnet）。

---

## 4. 选型建议对照表

| 用户场景 | 推荐后端组合 | 原因 |
| --- | --- | --- |
| 临时公网 BT / 开源数据集 / 边下边播 | `bit` 原生引擎（`native`） | 零配置启动、无需外部软件、自带 HTTP Range 流式输出 |
| 综合主力（PT 站 + 公网 + 影视自动化） | `qBittorrent` (v4.6/v5.x 白名单版) | 生态最全，API 最强，与 Prowlarr/*arr/RSS 完美配合 |
| 大容量 NAS 长线保种（数千蓝光原盘） | `Transmission` 或 `rTorrent` | 内存占用极低、长期稳定、避免 libtorrent 2.0 mmap 膨胀 |
| 高带宽 Seedbox 抢流刷上传 | `Deluge` + `ltconfig` 或 `qBittorrent` (lt 1.2) | 抢连 Peer 速度快，底层磁盘与连接参数可精细调优 |
| 混合重度玩家（公网 + PT 刷流 + NAS 保种） | `bit` 多 Profile 路由（`native` + `qb-ssd` + `tr-nas`） | 自动按私有标记/站点域名/体积与 BDMV 类型分流，统一由 CLI/MCP 调度 |
