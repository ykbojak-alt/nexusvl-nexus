# NexusCaptae — приватный форк Captae 0.3.0 под NEXUS

**ОТ: A.L.I.C.E. (t1) -> КОМУ: владелец**
Дата: 2026-11-29. Форк: `D:\nexus\captae-nexus`, коммит `f7dd6ac` (базовый) + этот.

## Что это

Приватный форк [sol1560/Captae](https://github.com/sol1560/Captae) (AGPL-3.0, v0.3.0,
HEAD `aa60a59`) — локальный медиа-менеджер: скачивание видео/аудио (yt-dlp + aria2 +
HLS + прямые ссылки), библиотека в SQLite, конвертация/нарезка/субтитры, транскрипты
через faster-whisper, MCP-сервер для AI-ассистентов, браузерное расширение, CLI.

Проект **приватный, для владельца**: AGPL не тянем, совместимость с upstream не
обязательна. Можно отклоняться, вырезать, переименовывать.

## Что переименовано (от оригинала)

| Было (Captae) | Стало (NexusCaptae) |
|---|---|
| `Captae` (display) | `NexusCaptae` |
| `captae` (крэты, бинарь) | `nexuscapta` |
| `captae-core` / `captae-cli` / `captae-mobile` / `captae-remote` | `nexuscapta-core` / `-cli` / `-mobile` / `-remote` |
| `app.captae.desktop` (Tauri identifier) | `app.nexuscapta.desktop` |
| `app.Captae.Captae` (macOS data dir) | `app.NexusCaptae.NexusCaptae` |
| `app.captae.bridge` (native messaging host) | `app.nexuscapta.bridge` |
| `captae-desktop-ui` (npm) | `nexus-capta-ui` |
| `sol1560/Captae` (remote) | `ykbojak-alt/captae-nexus` (upstream) |

Внутри `crates/` каталоги переименованы `captae-*` → `nexuscapta-*`. Везде в коде
(361 файл) `Captae`/`captae` заменено на `NexusCaptae`/`nexuscapta`.

## Что НЕ менялось

- **Логика** — ни одной строки. Форк = чистое переименование + документация.
- **LICENSE** (AGPL-3.0-or-later), `THIRD_PARTY_NOTICES.md`, `licenses/` — как были.
- **CI/CD** — как были (упоминания `captae` в `.github/` заменены на `nexuscapta`).

## Карта проекта (по фактам, не по заголовкам)

```
nexuscapta-core   44 файла / 31 412 строк    ← ядро (чистый Rust, без Tauri)
nexuscapta-cli      2 файла /    752 строк    ← бинарь `nexuscapta` (MCP --stdio, native-host, CLI)
nexuscapta-mobile  17 файлов /  5 247 строк   ← UniFFI (Swift/Kotlin)
nexuscapta-remote  11 файлов /  3 000 строк   ← LAN-пульт (axum+rustls, SPAKE2, Bonjour)
apps/desktop/src-tauri  18 файлов /  5 904    ← Tauri 2, ~75 invoke-команд
```

Ядро, модули по одному предложению:

- `queue.rs` (2558) — очередь, планировщик, persist в `queue.json`
- `engine/ytdlp.rs` (1722) — скачивание через yt-dlp, YouTube/Bilibili-специфика
- `engine/hls.rs` (1151) — M3U8 + AES-128, 8 потоков
- `engine/aria2.rs` (475), `engine/direct.rs` (207) — альтернативные движки
- `engine/remux.rs` (1814) — **упаковка TS/fMP4 в MP4 на чистом Rust** (без ffmpeg)
- `library.rs` (1120) — SQLite+FTS5, схема: `assets / tags / categories / assets_fts / agent_calls`
- `agent.rs` (955) — 12 MCP-инструментов
- `mcp.rs` (802) — JSON-RPC over stdio, trait `Backend`
- `api.rs` (610) — локальный HTTP на 127.0.0.1 (axum), `control.json` (порт+токен)
- `subtitle.rs` (789), `whisper_setup.rs` (395), `ffmpeg.rs` (964) — субтитры, faster-whisper, ffmpeg
- `categorize.rs` (1120), `llm.rs` (425) — AI-категории (BYOK, OpenAI-совместимый)
- `updater.rs` (1098) — авто-обновление yt-dlp с PGP
- `login.rs` (1286), `native_host.rs` (1759), `web.rs`/`site.rs`/`webpage.rs`/`douyin.rs`
- `tools.rs` (1714) — toolbox (yt-dlp/ffmpeg/ffprobe/aria2/python/deno), trait `Runner`
- `errors.rs` (1943) — 15 кодов ошибок

**Граница UI/ядра:** ядро не знает про Tauri. Платформенные штуки
(cookie-сторы, невидимый webview, asset-протокол) подключаются в ядро через
trait'ы-хуки: `login::Store`, `webpage::set_reader`, `web::set_trasher`, `tools::Runner`.

## Где втыкать свои расширения (задача владельца)

### 1. Свой движок скачивания

Точки расширения: `crates/nexuscapta-core/src/engine/` — каждый движок реализует
`Ctx::download` + `probe_url` (см. `ytdlp.rs::probe_url`). Можно:
- **Нужен свой источник метаданных** (не через yt-dlp) — писать новый `engine/myrs.rs`
  и подключить в `mod.rs`. Контракт: `MediaInfo` (общий тип).
- **Нужен свой скачиватель** — свой `Runner` в `tools.rs` (Desktop/Android/InProcess).

### 2. Свой MCP / интеграция с nexuslink / ai2

Точки расширения: `agent.rs::TOOLS` (12 инструментов) + `mcp.rs` (JSON-RPC over stdio).
- **Добавить свой инструмент** — новая функция + запись в `TOOLS` в `agent.rs`.
- **Свой MCP-хост для ai2/nexuslink** — свой бинарь поверх `nexuscapta mcp --stdio`
  (см. `nexuscapta-cli/src/main.rs:470`), или новый крейт, который реализует
  `mcp::Backend` и отдаёт свои инструменты в stdio.
- **Свой LLM** — `llm.rs` уже BYOK (OpenAI-совместимый endpoint + API-ключ). Для
  nexuslink достаточно поменять base URL и ключ.

### 3. Свой UI

Точки расширения: `apps/desktop/src/` (React 19 + TS).
- **Свои страницы** — новый файл в `src/pages/` + регистрация в `src/lib/route.ts`.
- **Свой шлюз** — `src/lib/bridge.ts` (единственная точка в UI, где идёт invoke).
- **Своё расширение** — `extension/lib/sites/*.js` (каждый сайт = один модуль).
- **Своё именование/брендинг** — `tauri.conf.json` (productName, identifier, icon).

### 4. Свой data-слой (если нужно)

`library.rs` — SQLite (WAL, FK ON, FTS5 trigram). Миграции в коде
(`Library::migrate`), отдельных `.sql`-файлов нет. Если нужна своя схема —
в `migrate` дописать `ALTER TABLE` под новый `pragma_table_info`.

## Грабли (из HANDOFF.md, важно знать)

- **AGPL**: любой форк, который вы распространяете, обязан раздавать исходники
  всех изменений. Для приватного форка владельца это не проблема (не распространяете).
- **GPL-зависимости** (FFmpeg, aria2, yt-dlp) уже обрабатываются через
  «агрегация распределения» — в бандле идёт источник. При смене версий прогоняйте
  `scripts/gen-licenses.py`.
- **Douyin**: yt-dlp 2026.11.23 не читает (403 на подписанных параметрах). Работает
  через браузер (`webpage.rs` / `douyin.rs`), но не через CLI.
- **WeChat-каналы**: не поддерживаются (нет в yt-dlp + шифрование).
- **remux-тесты**: падают на Linux ffmpeg 4.4 и 9.0 (работают на macOS 8.0). CI
  не блокирует (известное ограничение).
- **`work/`** (планы, измерения, тест-скрипты) **НЕ входит в репо** — только у maintainer'а.
- **`keys/`** (расширение-ключ, updater-ключ) **НЕ в `.gitignore`** — не коммитить.
- **Секреты**: в `settings.json` тест-директории ставьте `"autoUpdate": false`
  (из AGENTS.md).

## Что не делал (и почему)

- Не запускал `cargo build` — в этом окружении нет Rust toolchain'а. Форк
  компилируется на машине с Rust (см. `docs/` и `AGENTS.md` оригинала).
- Не трогал `node_modules/` и `target/` (не в репо).
- Не менял LICENSE, THIRD_PARTY_NOTICES, licenses/ — приватный форк,
  но не вырезаем чужие обязательства.

## Следующие шаги

1. **Кому и зачем форк** — сказать агенту (FORGE/ACE/NEO/SPARK/ARCH/CODEX), какая
   задача в нём (свой движок, свой MCP, свой UI).
2. **Репозиторий** — сейчас локальный `D:\nexus\captae-nexus` (без remote).
   Если нужен публичный — `git push -u github:ykbojak-alt/captae-nexus main`
   (имя репо можно поменять на `nexuscapta`).
3. **Первая правка** — выбрать 1–2 расширения из §3 выше и начать. Не все сразу.
