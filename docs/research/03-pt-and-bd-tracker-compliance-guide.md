# 调研报告三：PT 站与蓝光原盘（BD）站客户端白名单、协议合规与运维指南

> 目标：深入剖析国内外主流 PT 站（NexusPHP / UNIT3D / Gazelle）与高清/蓝光原盘（BDMV / BD ISO）站点的客户端白名单机制、PeerID/User-Agent 校验、`libtorrent 1.2 vs 2.0` 实务差异、H&R 考核、分片与跨站辅种规则，为 `bit` 的防封守卫（`ptguard`）与合规审计（`meta audit`）提供直接依据。

## 1. 主流 PT / BD 站点架构谱系

按后台源码与规则风格，PT 与蓝光原盘站点主要分为三大体系：

| 站点架构 | 代表站点 | 典型规则与技术特征 |
| --- | --- | --- |
| **NexusPHP（中文 PT 主力）** | M-Team、CHDBits、HDSky、TTG、HDHome、OurBits、Audiences、U2（动漫原盘） | 广泛采用魔力值（Bonus）鼓励大体积原盘长保；部分站点有严格 H&R（Hit & Run）与保种时间考核；客户端白名单对 qBittorrent / Transmission / Deluge / rTorrent 支持稳定，对魔改版（如 Enhanced Edition）严格封禁 |
| **UNIT3D（现代国际高清/原盘站）** | BeyondHD（BHD）、Blutopia（BLU）、Aither、FearNoPeer、SeedPool | 重视完整蓝光原盘（Full Disc BDMV/ISO）、Remux 与高质量 WEB-DL；原生支持 API Token / Torznab / IRC Announce，与 Prowlarr、Autobrr、cross-seed 集成度极高 |
| **Gazelle / 自研架构（顶级老牌站）** | PassThePopcorn（PTP）、HDBits、BroadcastheNet（BTN）、Redacted（RED）、Orpheus（OPS）、AnimeBytes（AB） | **白名单最严苛**：按精确小版本号审批客户端；部分站点禁止任意升级到刚发布的 qBittorrent 小版本，直至管理组验证无统计 Bug；彻底淘汰 μTorrent 2.2.1 等存在安全漏洞的老客户端 |

---

## 2. Tracker 如何校验客户端（为什么自研引擎不能直接连 PT）

每次向 Private Tracker 发起 Announce 请求时，客户端会暴露三层指纹：

1. **20 字节 PeerID（BEP 20 Azureus 风格）**  
   例如：
   - qBittorrent 4.6.7：`-qB4670-<12随机字节>`
   - qBittorrent 5.0.3：`-qB5030-<12随机字节>`
   - Transmission 4.0.6：`-TR4060-<12随机字节>`
   - Deluge 2.1.1：`-DE211s-<12随机字节>`
   - rTorrent 0.9.8：`-lt0D80-<12随机字节>`（对应 libTorrent 0.13.8）
2. **HTTP `User-Agent` 请求头**  
   例如 `qBittorrent/5.0.3`、`Transmission/4.0.6`、`Deluge/2.1.1 libtorrent/2.0.10.0`、`rtorrent/0.9.8/0.13.8`。
3. **行为指纹与协议合规**  
   - PeerID 与 User-Agent 必须一一对应且版本落在白名单区间。
   - **禁止开启 Anonymous Mode（匿名模式）**：qBittorrent 匿名模式会清空 User-Agent 并随机化 PeerID，导致 PT 站直接报错拒连。
   - **BEP 27 Private Flag**：当 `.torrent` 的 `info.private == 1` 时，必须彻底禁用 DHT、PEX（Peer Exchange）和 LSD（Local Service Discovery），只允许通过 Tracker 发现 Peer，防止私有种子信息外泄或绕过流量统计。
   - **严禁伪造指纹（Spoofing）**：通过改写第三方引擎的 PeerID/User-Agent 冒充 qBittorrent 是所有 PT 站的最高红线，Tracker 可通过请求头顺序、key 生成规律、port/numwant 行为、压缩支持和握手扩展位识破并永久封号。

### 客户端白名单状态速查

| 客户端 | 典型 PeerID 前缀 | 典型 User-Agent | PT 站通用合规状态 | 备注 |
| --- | --- | --- | --- | --- |
| **qBittorrent（官方稳定版）** | `-qBxxxx-` | `qBittorrent/x.y.z` | **白名单首选** | 升级前务必核对站点白名单，切勿自动更新；禁用匿名模式 |
| **Transmission（3.x / 4.x）** | `-TRxxxx-` | `Transmission/x.y.z` | **白名单首选** | 低内存长线保种神器 |
| **Deluge（2.x）** | `-DExxxx-` | `Deluge/x.y.z ...` | **白名单首选** | Seedbox 抢流主力，配合 `ltconfig` 调优 |
| **rTorrent（0.9.x / 0.15.x）** | `-ltxxxx-` | `rtorrent/...` | **白名单首选** | 上万种保种与高速盒子标配 |
| **BiglyBT** | `-BIxxxx-` | `BiglyBT x.y.z` | **多数允许** | 顶级小圈子白名单站需先查表 |
| **PicoTorrent** | `-PIxxxx-` | `PicoTorrent/...` | **视站点而定** | 协议合规但小众，严格白名单站常未收录 |
| **qBittorrent Enhanced Edition** | `-qB...`（变体） | 含 Enhanced 特征 | **大量 PT 封禁** | 反吸血补丁改变标准行为，严禁用于 PT |
| **rqbit / anacrolix / btget** | `-RQ...` / 自定义 | 自定义 | **绝大多数 PT 未收录** | 仅用于公网 BT 或明确允许的自建私有群 |
| **aria2** | `A2-x-y-z-` | `aria2/x.y.z` | **普遍封禁/受限** | 非专用 PT 客户端，统计与限流易违规 |
| **μTorrent 2.2.1** | `-UT2210-` | `uTorrent/2210` | **加速清退/已封禁** | 存在已知安全漏洞，众多顶级站已移出白名单 |
| **BitComet / 迅雷 / 离线挂载** | `-BCxxxx-` / `-XL...` | — | **全网 PT 封禁** | 迅雷吸血、BitComet 长效种子破坏 PT 公平性 |

---

## 3. `libtorrent 1.2` vs `libtorrent 2.0`：PT 大户的核心取舍

qBittorrent 和 Deluge 底层均依赖 `libtorrent-rasterbar`，但 1.2 与 2.0 在磁盘 I/O 架构上有根本差异：

| 维度 | `libtorrent 1.2` | `libtorrent 2.0` |
| --- | --- | --- |
| 磁盘 I/O 模型 | 传统 `read()` / `write()` + 应用层显式 Disk Cache | 默认转向 `mmap`（内存映射），缓存交由 OS Page Cache 管理（新版可选 POSIX `pread`/`pwrite`） |
| 协议特性 | 仅支持 BitTorrent v1 | 支持 BitTorrent v2（BEP 52 Merkle 树）与 Hybrid 混合种子 |
| 内存行为 | 可在 qB 设置中硬性限定 Cache 上限（如 1024–4096 MiB），行为可预测 | Linux / Docker 容器下容易出现 Page Cache 持续膨胀，在数千跨站辅种或 ZFS ARC 竞争下可能触发 OOM 或卡死；Windows 下 `mmap` 表现较差 |
| 蓝光原盘（BDMV）表现 | 连续大文件 + 多小 `.m2ts` 文件校验平稳 | 低配机械盘在 `mmap` 写回阶段易引发磁盘抖动，需调优 `disk_io_type` 或改用 POSIX 磁盘模式 |
| **实务建议** | 追求稳定刷流/保种且不需要 v2 时，**`libtorrent 1.2` 构建版（如部分 Docker 镜像提供的 `ltv1` 标签）仍是很多 PT 大户首选** | 使用 `libtorrent 2.0` 时务必更新至较新稳定版，按需配置 POSIX 磁盘 I/O、合理设置容器内存上限与 ZFS `zfs_arc_max` |

---

## 4. 蓝光原盘（BD / BDMV / BD ISO）专项规则

蓝光原盘（25 GB–100 GB+）是 HD/UHD PT 站最核心的高价值资源，常见形态为 **BDMV 散装目录**与 **BD ISO 镜像**。客户端、Agent 与制种工具必须遵守五条硬规则：

1. **目录结构完整性**
   - BDMV 散装原盘必须完整保留 `BDMV/`（含 `index.bdmv`、`MovieObject.bdmv`、`PLAYLIST/`、`CLIPINF/`、`STREAM/`）以及 `CERTIFICATE/` 目录。
   - **禁止**在下载或整理过程中删改内部文件、重命名 `.m2ts`、混入 `.DS_Store` / `Thumbs.db` / `.nfo` 垃圾文件，也不得擅自打包成 RAR/ZIP 重新发布。
2. **磁盘空间预分配（Pre-allocation）**
   - 面对 50 GB–100 GB 的原盘文件，必须启用全量预分配（或支持 `fallocate` 的稀疏安全模式），避免机械盘碎片化与高带宽下载时的磁盘过载（Disk Overloaded）。
3. **规范分片大小（Piece Size）**
   - 种子文件过大（分片过多）会显著拖慢 Tracker 解析和客户端校验；分片过大则影响小文件校验精度。业界通用 PT/BD 分片阶梯建议：
     - `< 512 MiB`：256 KiB – 512 KiB
     - `512 MiB – 2 GiB`：1 MiB – 2 MiB
     - `2 GiB – 8 GiB`：4 MiB
     - `8 GiB – 16 GiB`：8 MiB
     - `16 GiB – 64 GiB`（常规 BD25 / BD50）：**16 MiB**
     - `> 64 GiB`（UHD BD66 / BD100 / 全季合集）：**32 MiB**（一般不超过 32 MiB，保持总分片数在 1000–2500 之间）
4. **H&R（Hit & Run）与保种安全**
   - 蓝光原盘往往享有 Free/2xFree 促销，但也常伴随 48–168 小时以上的做种时长或分享率要求。
   - Agent 绝不能在任务刚达到 100% 时自动清理带 `hr` / `pt` / `keep` 标签或未达标的任务；删除前必须展示当前分享率、已做种时长并要求确认。
5. **跨站辅种（Cross-Seeding）与硬链接安全**
   - 同一份 BDMV 数据在站点 A（16 MiB 分片）和站点 B（32 MiB 分片）上具有不同的 `infohash`（不同分片大小或不同的 `info.source` 标记），可通过 **Hardlink（硬链接）** 零额外空间占用同时做种。
   - **硬性安全红线**：**绝对不能对未完成下载（进度 < 100%）的种子建立跨分片硬链接辅种**。不同分片边界重叠写入会导致两个任务互相破坏块校验。安全流程必须是：
     1. 确认源种子 100% 完成且校验通过；
     2. 为目标站点创建硬链接目录；
     3. 目标种子必须以 **暂停态（paused/stopped）** 添加；
     4. 执行 **Force Recheck** 确认 100% 匹配后再启动做种；
     5. 绝不手动篡改官方 `.torrent` 文件结构或注入外来 Tracker。

---

## 5. `bit` 的 PT/BD 合规设计落地

基于上述调研，`bit` 直接把合规原则固化为代码级护栏，而不是只停留在文档提醒：

1. **`ptguard` 白名单与私有种子守卫**
   - `bit add` 解析 `.torrent` 后自动检测 `info.private == 1` 与 Tracker 域名特征。
   - 若目标后端是非白名单引擎（`native` / `rqbit` / `aria2`），**默认拦截并报错**，同时提示将其路由到配置好的白名单后端（`qbittorrent` / `transmission` / `deluge` / `rtorrent`）。仅当用户显式传 `--allow-private-native`（用于自建无白名单私有群）时才放行。
   - 内建 `bit whitelist` 知识库命令，帮助人类与 Agent 实时查询各客户端的 PT 风险等级与建议。
2. **`redact` 全链路 Passkey 脱敏**
   - 所有 Tracker URL、错误信息、CLI JSON 与 MCP 响应默认自动遮蔽 `passkey=`、`authkey=`、`torrent_pass=`、`apikey=`、`token=` 以及 `/announce/<长十六进制串>`，防止敏感凭据进入 LLM 对话历史。
3. **`meta audit` PT/BD 体检器**
   - 一键扫描 `.torrent` 或待制种目录：检查 Private Flag、Source Tag、BitTorrent v1/v2/hybrid 兼容性、Piece Size 是否符合容量阶梯、BDMV/CERTIFICATE 结构完整性、以及是否误夹带 `.DS_Store` / `Thumbs.db` / 临时文件。
4. **`cross-seed` 安全预检**
   - 识别多后端或同后端中内容可辅种的候选任务，强制检查源任务是否 100% 完成、计算硬链接安全方案，并要求暂停添加 + 校验确认。
