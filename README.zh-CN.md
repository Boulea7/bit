# bit

简体中文 · [繁體中文](README.zh-TW.md) · [English](README.md) · [日本語](README.ja.md) · [Русский](README.ru.md)

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

用一个 Rust 程序管理 BitTorrent 任务。你可以在浏览器里拖入种子，在终端查看进度，再让 AI 助手通过 MCP 查询同一批任务。

## 选择下载方式

- **内置引擎** — 运行 `bit serve` 即可使用 librqbit 9.1.0。支持会话恢复、动态限速、分片查看和 HTTP 206 视频在线播放。
- **已有客户端** — 为每个连接单独配置一个后端。

  qBittorrent (v4/v5) · Transmission · Deluge · rTorrent · BiglyBT · rqbit · aria2

## 首次运行

建议采用 CI 的工具版本（Node.js 22、pnpm 12、稳定版 Rust，支持 2024 版）。`make build` 先将 React 前端编译到 `web/dist`，再编译 Rust 程序。优化构建用 `make build-release`，产物在 `target/release/bit`。

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./target/debug/bit serve --listen 127.0.0.1:19090
```

保留服务进程，打开 [Web 界面](http://127.0.0.1:19090/)。默认未设置认证令牌，请保持本机监听。在另一个终端进入仓库根目录，检查服务和后端。

```bash
export PATH="$PWD/target/debug:$PATH"
curl -fsS http://127.0.0.1:19090/api/v1/health
bit doctor
bit status --json
```

健康检查应返回 `"status":"ok"`。再看 `doctor` 中的 `[OK] native` 和各后端能力。若出现 `[ERR]`，请核对服务地址和 `profiles.native.url`，尤其是在更改端口后。

## 添加并检查任务

把公开的 Linux 发行版种子保存为 `linux.torrent`，或直接拖入网页。两种方式任选其一。将下方的 `HASH` 换成列表返回的完整哈希值。

```bash
bit add ./linux.torrent
bit ls --json --fields hash,name,progress,state
bit get HASH --include files,trackers,pieces
bit watch HASH --target 1.0 --jsonl
bit stream HASH 0
bit rm HASH --delete-files --dry-run
```

最后一条只预览删除。检查保种要求及 `hr`、`keep`、`pt-perm` 保护标签。默认情况下，用 `bit rm` 删除文件或受保护的任务需要加 `--confirm`。

## 配置与私有站点

缺少配置时使用默认值。`bit config init` 可生成 `~/.config/bit/config.yaml`。参考[示例配置](examples/config.example.yaml)按需添加后端，用 `--profile pt-qb` 指定示例中的客户端。配置支持 `${ENV_VAR}`，未设置的变量会替换为空字符串。

默认策略阻止已识别的私有种子进入 native、rqbit 和 aria2。请配置站点允许的客户端和版本，核对路由规则。不要伪造 PeerID 或 User-Agent。发布日志前检查脱敏结果。

## 自动化接口

网页可管理标签、分类、Tracker 域名分组、监控目录、时段限速、分享率组、事件钩子、IP 过滤表、RSS 规则、调优预设和索引器，也能查看文件、对等节点和 Tracker。外部客户端支持的操作各不相同。接入 qBittorrent 或 Transmission 工具前请核对所需接口。

用 `bit auto ratio-run --json` 预览分享率规则，加 `--apply` 执行一次。启用[相应配置](examples/config.example.yaml#L136)后，`bit serve` 每 10 秒扫描监控目录，每 30 秒执行分享率规则。手动运行 `bit auto watch-scan` 会立即导入种子。

| HTTP | URL |
| --- | --- |
| REST | `/api/v1/status` |
| SSE | `/api/v1/events` |
| Range | `/api/v1/stream/native/<hash>/<file_idx>` |
| qBittorrent WebAPI v2 | `/api/v2/app/webapiVersion` |
| Transmission RPC v17 | `/transmission/rpc` |
| MCP (Streamable HTTP) | `http://127.0.0.1:19090/mcp` |

qBittorrent 和 Transmission 兼容接口通常查询和控制 `default_profile`，新增任务可能按路由规则分配到其他后端。两个接口都会把删除请求直接交给后端，没有命令行的确认步骤。Transmission 返回 HTTP 409 时，请带上响应中的 `X-Transmission-Session-Id` 请求头重试。

使用 [MCP 客户端示例](examples/mcp-client-config.json)时，把程序和 `BIT_CONFIG` 改为绝对路径。标准输入输出模式运行 `bit mcp --transport stdio`，访问内置引擎仍需保持 `bit serve` 运行。将 `bit_search` 返回的 `search_result_id` 交给 `bit_add_torrent`，避免把私有下载链接发送给模型。

## 指南与设计

- [命令行](docs/guides/cli-reference.md) · [MCP 接入](docs/guides/mcp-integration.md) · [私有站点与蓝光](docs/guides/pt-workflow.md) · [智能体技能](skills/bit-torrent/SKILL.md)
- [生态调研](docs/research/01-existing-agent-torrent-landscape.md) · [客户端对比](docs/research/02-mainstream-clients-capability-matrix.md) · [站点规则](docs/research/03-pt-and-bd-tracker-compliance-guide.md) · [架构](docs/research/04-agent-native-architecture-and-spec.md)
- [参与开发](CONTRIBUTING.md) (`make web` → `make check`) · [MIT](LICENSE)
