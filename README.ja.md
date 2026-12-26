# bit

[简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · [English](README.md) · 日本語 · [Русский](README.ru.md)

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

Rust 製の実行ファイルひとつで BitTorrent のダウンロードを管理できます。ブラウザーにトレントをドロップし、ターミナルで進捗を確認したり、MCP 経由で AI アシスタントに同じタスクの状況を問い合わせたりできます。

## バックエンドを選ぶ

- **内蔵エンジン** — `bit serve` で librqbit 9.1.0 が起動します。セッションの保存、高速再開、速度制限の変更、ピースマップの表示、HTTP 206 によるストリーミング再生に対応しています。
- **既存のクライアント** — 接続先ごとにプロファイルを設定できます。

  qBittorrent (v4/v5) · Transmission · Deluge · rTorrent · BiglyBT · rqbit · aria2

## ビルドと起動

CI と同じ Node.js 22、pnpm 12、Edition 2024 対応の安定版 Rust を推奨します。`make build` は React アプリを `web/dist` に出力してから Rust をコンパイルします。`make build-release` を使うと、最適化した実行ファイルが `target/release/bit` に生成されます。

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./target/debug/bit serve --listen 127.0.0.1:19090
```

サーバーを起動したまま [Web UI](http://127.0.0.1:19090/) を開きます。初期設定では認証トークンが空なので、待ち受けはループバックに限定してください。別のターミナルでリポジトリのルートに移動し、次のコマンドを実行します。

```bash
export PATH="$PWD/target/debug:$PATH"
curl -fsS http://127.0.0.1:19090/api/v1/health
bit doctor
bit status --json
```

ヘルスチェックで `"status":"ok"` が返ることを確認し、`doctor` で `[OK] native` と各接続先の対応機能を確認します。`[ERR]` が出た場合、特にポートを変更した場合は、待ち受けアドレスと `profiles.native.url` を照合してください。

## ダウンロードの追加と確認

Linux ディストリビューションの公開トレントを `linux.torrent` として保存します。ブラウザーにドロップした場合は最初のコマンドを省略してください。`HASH` は一覧に表示されたハッシュ値全体に置き換えます。

```bash
bit add ./linux.torrent
bit ls --json --fields hash,name,progress,state
bit get HASH --include files,trackers,pieces
bit watch HASH --target 1.0 --jsonl
bit stream HASH 0
bit rm HASH --delete-files --dry-run
```

最後のコマンドは削除対象の確認のみです。シード義務と保護タグ `hr`、`keep`、`pt-perm` を確認してください。既定では、`bit rm` でファイルや保護対象を削除するには `--confirm` が必要です。

## プロファイルとプライベートトラッカー

設定ファイルがない場合は既定値が使われます。`bit config init` で `~/.config/bit/config.yaml` を作成し、[設定例](examples/config.example.yaml)を参考に接続先を追加します。例の qBittorrent は `--profile pt-qb` で指定できます。`${ENV_VAR}` は環境変数の値に展開され、未設定なら空文字列になります。

既定では、プライベートと判定されたトレントを native、rqbit、aria2 に追加できません。トラッカーが許可したクライアントとバージョンを使用し、振り分けルールを確認してください。PeerID や User-Agent の偽装は避け、ログの共有前には機密情報が伏せられていることを確認してください。

## 自動化

Web UI ではタグ、カテゴリー、トラッカー別フィルター、監視フォルダー、帯域スケジュール、レシオグループ、イベントフック、IP ブロックリスト、RSS ルール、チューニングプリセット、インデクサーを管理し、ファイル、ピア、トラッカーを確認できます。対応する操作は接続先によって異なります。qBittorrent や Transmission 用ツールと連携する前に必要な API を確認してください。

`bit auto ratio-run --json` で共有比率ルールの適用結果をプレビューできます。`--apply` を付けると一度だけ実行します。[該当の設定](examples/config.example.yaml#L136)を有効にすると、`bit serve` は 10 秒ごとに監視フォルダーをスキャンし、30 秒ごとに共有比率ルールを適用します。`bit auto watch-scan` はその場でトレントを取り込みます。

| HTTP | URL |
| --- | --- |
| REST | `/api/v1/status` |
| SSE | `/api/v1/events` |
| Range | `/api/v1/stream/native/<hash>/<file_idx>` |
| qBittorrent WebAPI v2 | `/api/v2/app/webapiVersion` |
| Transmission RPC v17 | `/transmission/rpc` |
| MCP (Streamable HTTP) | `http://127.0.0.1:19090/mcp` |

qBittorrent と Transmission の互換 API では、通常は `default_profile` が照会と操作の対象です。新しいダウンロードはルールに従って別の接続先に振り分けられることがあります。どちらの API も CLI の確認手順を経ずに削除要求を送ります。Transmission が HTTP 409 を返したら、応答の `X-Transmission-Session-Id` ヘッダーを付けて再試行してください。

[MCP クライアントの設定例](examples/mcp-client-config.json)の実行ファイルと `BIT_CONFIG` には絶対パスを指定します。標準入出力を使う場合は `bit mcp --transport stdio` を実行します。内蔵エンジンを使う間は `bit serve` も起動しておきます。非公開のダウンロード URL をモデルに渡さずに済むよう、`bit_search` が返す `search_result_id` を `bit_add_torrent` に渡します。

## ガイドと設計資料

- [CLI リファレンス](docs/guides/cli-reference.md) · [MCP 連携](docs/guides/mcp-integration.md) · [プライベートトラッカーと Blu-ray](docs/guides/pt-workflow.md) · [エージェント用スキル](skills/bit-torrent/SKILL.md)
- [動向調査](docs/research/01-existing-agent-torrent-landscape.md) · [クライアント比較](docs/research/02-mainstream-clients-capability-matrix.md) · [トラッカーの規則](docs/research/03-pt-and-bd-tracker-compliance-guide.md) · [アーキテクチャ](docs/research/04-agent-native-architecture-and-spec.md)
- [開発への参加](CONTRIBUTING.md) (`make web` → `make check`) · [MIT](LICENSE)
