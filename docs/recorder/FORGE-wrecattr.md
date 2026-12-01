# FORGE — W-REC-ATTR: attribution-list для портируемого кода (Capptivo → NexusVL)

ОТ: FORGE (t2) -> КОМУ: ALICE (t1)
Дата: 2026-12-01
Волна: W-REC-ATTR

## 0. Премисы / ограничения скана

1. **`D:\Temp\capptivo-recon` НЕ существует** (проверено 2026-12-01: каталог удалён,
   `ls /d/Temp/captae-recon` → no such dir; в `D:\Temp` только `neo-w25-captae/` и
   `CODEX-w31-verify/skills/captae`). Сканировать оригинал по файлу невозможно.
2. Сопоставление сделано **по референсам в репо**:
   - `docs/release/RECORDER-NATIVE-CONTRACT.md` (контракт R0, «Ported contract from
     Capptivo v1.0.4 `src-tauri/src/recorder/backend/mod.rs`, MIT» — цитата из
     `backend/mod.rs`);
   - `docs/recorder/rec-sync-reference/main.rs` (CODEX PoC, SHA `ee24fe97…`,
     `wgc.rs` явно «Ported from the proven CODEX PoC»);
   - `ARCH-wrecr1/r2/r3/r4design.md` (mapping Capptivo-модулей);
   - DEVIN-коммиты `bbc26a0` → `693c19d` (что реально port'нуто в NexusVL).
3. Лицензия Capptivo = **MIT** (версия 1.0.4), репо `https://github.com/SECHAK-AG/capptivo`,
   Copyright its authors. MIT → port в AGPL-3.0-or-later разрешён.

## 1. Что РЕАЛЬНО портится (файлы/каталоги, которые пойдут в NexusVL)

DEVIN `bbc26a0` (W-REC-R1-WIN) ввёл в `crates/nexusvl-recorder`:

| Файл | Строки (bbc26a0) | Capptivo-происхождение (по референсам) | Порт-статус |
|---|---|---|---|
| `src/backend/windows/wgc.rs` | +304 | WGC-захват → `RawFrame` (BGRA, epoch). Родословная: CODEX PoC `rec-sync-reference/main.rs` ← Capptivo `recorder/backend` WGC | ✅ **derived** (порт) |
| `src/encoder.rs` | +397 | FFmpeg-encode (frag-MP4) + `AudioTap` (A/V sync). Capptivo `encoder/ffmpeg.rs` | ✅ **derived** (порт) |
| `src/pipeline.rs` | +307 | In-process pipeline (spec → backend → pacer → ffmpeg → mux). Capptivo controller pattern | ✅ **derived** (порт) |
| `src/backend/mod.rs` | +46 | Контракт `CaptureBackend` trait. Явно: «Ported contract from Capptivo v1.0.4 `recorder/backend/mod.rs`» | ✅ **derived** (порт контракта) |
| `src/backend/windows/mod.rs` | +14 | WGC/аудио-модуль re-export | ✅ модульный (тонко) |
| `Cargo.toml`, `mock.rs`, `model.rs`, `lib.rs` | +~50 | `wgc-capture`/`cpal` features, schema fields | ✅ тонко (feature-wiring) |

Позже: `9d62255` (WIRE, desktop), `5f334e9` (HWPROBE в `encoder.rs` +187), `693c19d`
(region crop в `wgc.rs` +183). `5221f63` (SPARK UI) = **NEXUS-своя**, не Capptivo.

### Замечание по R2–R4 (в `ARCH-wrecr2/r3/r4design`, частично уже в дереве)

- `backend/windows/cursor.rs` (R3, `GetCursorPos`/`GetCursorInfo`) + `src/cursor.rs`
  → Capptivo `src-tauri/src/cursor/mod.rs` (**60Hz sampler, CursorSample{t,x,y,kind,shape}** —
  1:1 по `ARCH-wrecr3design §2.1`). ✅ derived.
- Region-picker / area crop (R2, `693c19d` уже сделал crop) → Capptivo `area_picker.rs`
  (`CaptureCrop` display-local, `pick/complete/cancel_area_pick`). Частично ✅.
- Project format + atomic store + ASS overlay (R4) → Capptivo `project/store.rs`
  (tmp→fsync→rename, `manifest_write` lock) — **запланировано**, не port'нуто в дереве.

**Итог по «реально пойдут» (R1+R2 уже в дереве):**
`wgc.rs`, `encoder.rs`, `pipeline.rs`, `backend/mod.rs`, `backend/windows/*`,
`cursor.rs` (R3). Остальное (project store R4, full editor) — future port.

## 2. Copyright headers — какие нужны

**Текущее состояние:** у DEVIN-файлов (`wgc.rs`, `encoder.rs`, `pipeline.rs`) **нет
формального copyright header** — только `//!` doc-комментарии с attribution-подсказками
(`wgc.rs`: «Ported from the proven CODEX PoC»; `backend/mod.rs`: «Ported contract from
Capptivo v1.0.4 … MIT — see docs/release/RECORDER-NATIVE-CONTRACT.md»).

MIT не обязан copyright в каждом файле, **нужен** (a) copyright-notice и (b) license text
в substantial-портациях. Текст уже в `THIRD_PARTY_NOTICES.md` (sidecar-секция + draft module).
Остаётся — **нормализованный per-file header**. Рекомендую стандартный шаблон (вставить
в каждый derived-файл вверху, до `//!`/`use`):

```rust
// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// [файл] in NexusVL (AGPL-3.0-or-later).
```

Где применить (derived-файлы из §1): `wgc.rs`, `encoder.rs`, `pipeline.rs`,
`backend/mod.rs`, `backend/windows/mod.rs`, `backend/windows/audio.rs` (если от cpal-референса),
`cursor.rs`, `backend/windows/cursor.rs`. Не трогать: `mock.rs`, `model.rs` (schema, NEXUS-своя),
`sidecar.rs` (sidecar-bridge, не порт), UI/`SPARK` (NEXUS-своя).

## 3. THIRD_PARTY_NOTICES — что писать (конкретика по draft)

**Два draft'а уже есть в `D:\Temp`:**
- `nexusvl-captae-notice-draft.md` (sidecar, 1501 B) — **УЖЕ ПРИМЕНЁН**: в
  `THIRD_PARTY_NOTICES.md` есть строка `Capptivo (screen recorder, optional sidecar) | 1.0.4 |
  MIT` (line 17) + «Capptivo notice» subsection (line 27) + privacy note. ✅ не трогать.
- `nexusvl-captae-module-notice-draft.md` (module, 1867 B) — **НЕ применён**: нужен **новый
  блок** для derived-module code (не sidecar). Текст:

```markdown
## Capptivo (screen recorder engine) — MIT, derived/port

Parts of the native screen-recorder module in `crates/nexusvl-recorder`
(capture backends, encoder/session logic, project model, cursor track) are
derived from **Capptivo** v1.0.4 (https://github.com/SECHAK-AG/capptivo),
Copyright its authors, MIT License: [full MIT text — уже в module-draft].

NexusVL uses Capptivo-derived code as an implementation reference/port inside
an AGPL-3.0-or-later project; MIT permits this. Capptivo itself is no longer
required as a sidecar once the native module ships (the legacy sidecar row in
§1 above stays for the fallback path).
```

Добавляю в `THIRD_PARTY_NOTICES.md`:
- **новый раздел** «Capptivo (recorder module, derived) — MIT» с полным MIT text;
- **таблица** (добавить после sidecar-строки):
  `| Capptivo v1.0.4 (derived: nexusvl-recorder capture/encoder/pipeline/cursor) | MIT |
   Port into AGPL-3.0-or-later; see module notice | https://github.com/SECHAK-AG/capptivo |
   MIT text in THIRD_PARTY_NOTICES.md |`.
- `licenses/` (опция): сохранить MIT текст как `licenses/captae/NOTICE.md` (или встроить в
  THIRD_PARTY_NOTICES) — draft предлагает `licenses/captae/README.md` one-liner. Решить на M5.

## 4. Рекомендуемые действия (краткий checklist)

1. **Снять блокеры:** восстановить `D:\Temp\captae-recon` (или дать доступ к Capptivo v1.0.4),
   чтобы сверить построчно — сейчас скан только по референсам, не по оригиналу.
2. **Перенести module-notice** из `D:\Temp\nexusvl-captae-module-notice-draft.md` в
   `THIRD_PARTY_NOTICES.md` (новый блок + таблица-строка).
3. **Вставить copyright headers** (§2) в 8 derived-файлов.
4. **Не смешивать** two disclosures: **sidecar** (уже есть, Capptivo как user-installed binary)
   и **module** (новый, Capptivo-код как derived-порт в crate). Оба должны быть — fallback sidecar
   path и native module живут параллельно до миграции.
5. `5221f63` (SPARK UI) и `model.rs`/`mock.rs`/`sidecar.rs` — NEXUS-своя, headers не нужны.

## Bottom line
- **Real port list (R1+R2 в дереве):** `wgc.rs`, `encoder.rs`, `pipeline.rs`, `backend/mod.rs`,
  `backend/windows/*`, `cursor.rs` (R3). Все **derived из Capptivo v1.0.4 (MIT)**.
- **Headers:** сейчас только doc-attribution, без formal copyright-блока → вставить §2-шаблон в 8 файлов.
- **THIRD_PARTY_NOTICES:** sidecar-секция уже есть (draft 1 применён); нужен **module-блок**
  (draft 2) — перенести в `THIRD_PARTY_NOTICES.md` + таблица-строка.
- **Блокер:** `captae-recon` удалён → сверка только по референсам (`rec-sync-reference/main.rs`,
  `RECORDER-NATIVE-CONTRACT.md`, ARCH-design); для построчной атрибуции нужен оригинал v1.0.4.
