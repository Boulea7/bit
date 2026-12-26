# bit

[简体中文](README.zh-CN.md) · 繁體中文 · [English](README.md) · [日本語](README.ja.md) · [Русский](README.ru.md)

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

用一個 Rust 程式管理 BitTorrent 任務。你可以在瀏覽器拖入種子，在終端機查看進度，再讓 AI 助理透過 MCP 查詢同一批任務。

## 選擇下載方式

- **內建引擎** — 執行 `bit serve` 即可使用 librqbit 9.1.0。支援續傳、動態限速、檢視分片及 HTTP 206 影音串流。
- **現有用戶端** — 為每個連線建立獨立設定。

  qBittorrent (v4/v5) · Transmission · Deluge · rTorrent · BiglyBT · rqbit · aria2

## 首次執行

建議沿用 CI 的工具版本（Node.js 22、pnpm 12、支援 2024 版的穩定版 Rust）。`make build` 先將 React 前端編譯至 `web/dist`，再編譯 Rust 程式。若要最佳化，請執行 `make build-release`，執行檔位於 `target/release/bit`。

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./target/debug/bit serve --listen 127.0.0.1:19090
```

讓服務持續執行，開啟 [Web 介面](http://127.0.0.1:19090/)。預設未設定驗證權杖，請僅監聽本機位址。在另一個終端機進入專案根目錄，檢查服務及後端。

```bash
export PATH="$PWD/target/debug:$PATH"
curl -fsS http://127.0.0.1:19090/api/v1/health
bit doctor
bit status --json
```

健康檢查應回傳 `"status":"ok"`。再查看 `doctor` 列出的 `[OK] native` 及各後端支援的功能。若出現 `[ERR]`，請核對服務位址和 `profiles.native.url`，尤其是變更連接埠後。

## 新增並檢查任務

將公開的 Linux 發行版種子存成 `linux.torrent`，或直接拖曳至網頁。兩種方式擇一即可。將下方的 `HASH` 換成清單中的完整雜湊值。

```bash
bit add ./linux.torrent
bit ls --json --fields hash,name,progress,state
bit get HASH --include files,trackers,pieces
bit watch HASH --target 1.0 --jsonl
bit stream HASH 0
bit rm HASH --delete-files --dry-run
```

最後一行只會預覽刪除結果。請檢查做種要求及 `hr`、`keep`、`pt-perm` 保護標籤。依預設，用 `bit rm` 刪除檔案或受保護的任務時須加上 `--confirm`。

## 設定與私人站台

沒有設定檔時會採用預設值。執行 `bit config init` 可產生 `~/.config/bit/config.yaml`。參考[設定範例](examples/config.example.yaml)新增後端，用 `--profile pt-qb` 指定範例中的用戶端。設定檔支援 `${ENV_VAR}`，未設定的變數會替換成空字串。

預設規則會阻擋已辨識的私人種子進入 native、rqbit 和 aria2。請設定站台允許的用戶端與版本，並核對路由規則。請勿偽造 PeerID 或 User-Agent。分享紀錄前請確認已遮蔽敏感資訊。

## 自動化介面

網頁可管理標籤、分類、Tracker 網域篩選、監控資料夾、時段限速、分享率組、事件鉤子、IP 封鎖清單、RSS 規則、調校預設與索引器，也能檢視檔案、連線節點與 Tracker。各用戶端支援的操作不同。串接 qBittorrent 或 Transmission 工具前請確認所需的 API。

用 `bit auto ratio-run --json` 預覽分享率規則，加上 `--apply` 可執行一次。啟用[對應設定](examples/config.example.yaml#L136)後，`bit serve` 每 10 秒掃描監控資料夾，每 30 秒套用分享率規則。手動執行 `bit auto watch-scan` 會立即匯入種子。

| HTTP | URL |
| --- | --- |
| REST | `/api/v1/status` |
| SSE | `/api/v1/events` |
| Range | `/api/v1/stream/native/<hash>/<file_idx>` |
| qBittorrent WebAPI v2 | `/api/v2/app/webapiVersion` |
| Transmission RPC v17 | `/transmission/rpc` |
| MCP (Streamable HTTP) | `http://127.0.0.1:19090/mcp` |

qBittorrent 和 Transmission 相容介面通常查詢及控制 `default_profile`，新增任務可能依路由規則分配到其他後端。兩個介面都會將刪除要求直接交給後端，沒有命令列的確認步驟。Transmission 傳回 HTTP 409 時，請在下次請求中帶上回應的 `X-Transmission-Session-Id` 標頭。

使用 [MCP 用戶端範例](examples/mcp-client-config.json)時，請將執行檔與 `BIT_CONFIG` 改為絕對路徑。標準輸入輸出模式使用 `bit mcp --transport stdio`，存取內建引擎時仍須讓 `bit serve` 持續執行。將 `bit_search` 回傳的 `search_result_id` 傳給 `bit_add_torrent`，避免將私人下載連結傳給模型。

## 指南與設計

- [命令列](docs/guides/cli-reference.md) · [MCP 整合](docs/guides/mcp-integration.md) · [私人站台與藍光](docs/guides/pt-workflow.md) · [代理程式技能](skills/bit-torrent/SKILL.md)
- [生態調查](docs/research/01-existing-agent-torrent-landscape.md) · [用戶端比較](docs/research/02-mainstream-clients-capability-matrix.md) · [站台規則](docs/research/03-pt-and-bd-tracker-compliance-guide.md) · [架構](docs/research/04-agent-native-architecture-and-spec.md)
- [參與開發](CONTRIBUTING.md) (`make web` → `make check`) · [MIT](LICENSE)
