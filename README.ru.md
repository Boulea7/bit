# bit

[简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · [English](README.md) · [日本語](README.ja.md) · Русский

[![CI](https://github.com/Boulea7/bit/actions/workflows/ci.yml/badge.svg)](https://github.com/Boulea7/bit/actions/workflows/ci.yml)

Один исполняемый файл на Rust позволяет управлять загрузками BitTorrent из разных интерфейсов. Перетащите торрент в окно браузера, проверьте ход загрузки в терминале или запросите сведения о той же задаче у ИИ-помощника через MCP.

## Выбор клиента

- **Встроенный движок** — Команда `bit serve` запускает librqbit 9.1.0. Доступны сохранение сеанса, быстрое возобновление загрузок, изменение лимитов скорости на лету, карта частей и потоковое воспроизведение по HTTP 206.
- **Внешние клиенты** — Для каждого подключения создайте отдельный профиль.

  qBittorrent (v4/v5) · Transmission · Deluge · rTorrent · BiglyBT · rqbit · aria2

## Сборка и запуск

Рекомендуем версии из CI (Node.js 22, pnpm 12 и стабильный Rust с поддержкой редакции 2024). Команда `make build` собирает приложение React в `web/dist`, затем компилирует код на Rust. Для оптимизированной сборки используйте `make build-release`. Исполняемый файл появится в `target/release/bit`.

```bash
git clone https://github.com/Boulea7/bit.git
cd bit
make build
./target/debug/bit serve --listen 127.0.0.1:19090
```

Оставьте сервер запущенным и откройте [веб-интерфейс](http://127.0.0.1:19090/). По умолчанию токен доступа не задан, поэтому оставьте сервер на локальном адресе. Во втором терминале перейдите в корень репозитория и выполните проверку.

```bash
export PATH="$PWD/target/debug:$PATH"
curl -fsS http://127.0.0.1:19090/api/v1/health
bit doctor
bit status --json
```

В ответе сервера должно быть `"status":"ok"`. В выводе `doctor` найдите `[OK] native` и список возможностей каждого профиля. Если видите `[ERR]`, сверьте адрес сервера с `profiles.native.url`, особенно после смены порта.

## Добавление и проверка загрузки

Сохраните открытый торрент дистрибутива Linux под именем `linux.torrent` или перетащите его в браузер и пропустите первую команду. Замените `HASH` полным хешем из списка.

```bash
bit add ./linux.torrent
bit ls --json --fields hash,name,progress,state
bit get HASH --include files,trackers,pieces
bit watch HASH --target 1.0 --jsonl
bit stream HASH 0
bit rm HASH --delete-files --dry-run
```

Последняя команда лишь показывает последствия удаления. Проверьте требования к раздаче и защитные метки `hr`, `keep`, `pt-perm`. По умолчанию команда `bit rm` требует `--confirm` для удаления файлов или защищённых задач.

## Профили и закрытые трекеры

Если файла настроек нет, действуют значения по умолчанию. Создайте `~/.config/bit/config.yaml` командой `bit config init` и добавьте нужные профили из [примера](examples/config.example.yaml). Для выбора qBittorrent из примера укажите `--profile pt-qb`. Вместо `${ENV_VAR}` подставляется значение переменной окружения. Если переменная не задана, подставляется пустая строка.

По умолчанию торренты, распознанные как приватные, нельзя добавить в native, rqbit и aria2. Выберите разрешённые трекером клиент и версию, проверьте правила маршрутизации. Не подменяйте PeerID и User-Agent. Перед публикацией журналов убедитесь, что секреты скрыты.

## Автоматизация

В веб-интерфейсе можно управлять метками, категориями, фильтром по трекерам, отслеживаемыми папками, расписанием скорости, группами рейтинга, хуками событий, IP-фильтром, правилами RSS, пресетами настройки и индексаторами, а также просматривать файлы, пиры и трекеры. Набор операций зависит от клиента. Перед подключением инструментов для qBittorrent или Transmission проверьте поддержку нужных методов API.

Команда `bit auto ratio-run --json` показывает, какие правила рейтинга сработают. Добавьте `--apply`, чтобы применить их один раз. Если включены [соответствующие настройки](examples/config.example.yaml#L136), `bit serve` проверяет папки каждые 10 секунд и применяет правила рейтинга каждые 30 секунд. Команда `bit auto watch-scan` сразу импортирует торренты.

| HTTP | URL |
| --- | --- |
| REST | `/api/v1/status` |
| SSE | `/api/v1/events` |
| Range | `/api/v1/stream/native/<hash>/<file_idx>` |
| qBittorrent WebAPI v2 | `/api/v2/app/webapiVersion` |
| Transmission RPC v17 | `/transmission/rpc` |
| MCP (Streamable HTTP) | `http://127.0.0.1:19090/mcp` |

API совместимости с qBittorrent и Transmission обычно используют `default_profile` для запросов и управления. Правила маршрутизации могут направить новую загрузку другому клиенту. Оба API передают запросы на удаление напрямую, без подтверждения в CLI. Если Transmission вернул HTTP 409, повторите запрос с заголовком `X-Transmission-Session-Id` из ответа.

В [примере настроек клиента MCP](examples/mcp-client-config.json) укажите абсолютные пути к исполняемому файлу и файлу конфигурации в `BIT_CONFIG`. Для работы через стандартные потоки запустите `bit mcp --transport stdio`. Для встроенного движка также нужен работающий `bit serve`. Передавайте в `bit_add_torrent` идентификатор `search_result_id` из ответа `bit_search`, чтобы закрытые ссылки не попали в контекст модели.

## Руководства и устройство проекта

- [Справочник CLI](docs/guides/cli-reference.md) · [Интеграция с MCP](docs/guides/mcp-integration.md) · [Закрытые трекеры и Blu-ray](docs/guides/pt-workflow.md) · [Навык для агента](skills/bit-torrent/SKILL.md)
- [Обзор экосистемы](docs/research/01-existing-agent-torrent-landscape.md) · [Сравнение клиентов](docs/research/02-mainstream-clients-capability-matrix.md) · [Правила трекеров](docs/research/03-pt-and-bd-tracker-compliance-guide.md) · [Архитектура](docs/research/04-agent-native-architecture-and-spec.md)
- [Участие в разработке](CONTRIBUTING.md) (`make web` → `make check`) · [MIT](LICENSE)
