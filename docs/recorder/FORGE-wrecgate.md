# FORGE — W-REC-GATE: readiness gate для flip `recorder_enabled` / native-default

ОТ: FORGE (t2) -> КОМУ: ALICE (t1)
Дата: 2026-12-01
Волна: W-REC-GATE

## 0. Что flip-нет

Текущее состояние (на `5f334e9`):
- `recorder_enabled: false` дефолт (`crates/nexusvl-core/src/config.rs:245`).
- `native-recorder` cargo feature = off by default; `recorder_native.rs` — за ней
  (`#[cfg(all(feature = "native-recorder", windows))]`).
- Sidecar (Capptivo) — fallback, пока flip не сделан.

**Flip-цель:** `recorder_enabled: true` + `native-recorder` = default. Sidecar остаётся как
fallback, но UI-дефолт = native module.

## 1. R-статусы (что должно быть real-test passed)

По `FORGE-wrecaccept.md` (revised @5f334e9):

| R | Статус | Flip-blocker? |
|---|---|---|
| **R0** (контракт) | ✅ closed (дефолт 29/29, `--all-features` 31/0/1) | нет |
| **R1** (WGC+cpal+ffmpeg) | ✅ **compile closed @5f334e9**; **real-захват = manual roy1** (WGC не headless, `wgc_smoke_records_mp4` `#[ignore]`) | **да — real-test required** |
| **R2** (region picker+mic+permissions) | 📐 design only (crop в `wgc.rs` есть @`693c19d`, picker/mic/permissions не реализованы) | **да — R2 picker+mic required** |
| **R3** (camera+cursor+FX MVP) | 📐 design only (`cursor.rs` R3 data-capture есть, camera=webview MVP, live-FX=0.6+) | **не blocker** (R3 data-capture + camera MVP достаточно для flip) |
| **R4** (timeline/annotations/project/editor MVP) | 📐 design only (project format v1, atomic store, ASS-overlay burn-in) | **не blocker** (R4 = post-flip, но editor parity MVP желательно перед GA) |

### Gate checklist (required for flip)

- [x] **R1 real-WGC capture (manual roy1):** `cargo test -p nexusvl-recorder --features wgc-capture -- --ignored wgc_smoke` → **3/3 PASS** @`76aa0cc` (worktree `D:\Temp\nexusvl-smoke`). Test suite: `wgc_smoke_records_mp4`, `wgc_smoke_crop_records_region`, `wgc_smoke_cursor_records_track` (2.26s).
- [ ] **R2 region picker + mic:** picker overlay (transparent webview), crop в
      `RecorderConfig`, `list_microphones` (cpal≥0.17), warm/cool, mic privacy path
      (`ms-settings:privacy-microphone`). Manual roy1.
- [ ] **R2 permission model:** `recorder_check_permissions()` на Windows →
      `screen_recording = Granted` (нет TCC), mic = Granted/NotDetermined.
- [ ] **R3 data-capture contract:** `cursor.json` (60Hz, normalized), camera
      `camera_offset_ms` (MVP webview), metadata для post-FX. R3 live-FX = 0.6+ (не flip-blocker).
- [ ] **R4 project format MVP:** `project.json` schemaVersion=1, atomic store
      (tmp→fsync→rename), `meta.json`, `annotations.json` (MVP text/box).
      **R4 editor parity = post-flip** (не required для flip, но для GA).

## 2. Platform backends (real-test per OS)

| OS | Backend | Real-test status | Flip-gate |
|---|---|---|---|
| **Windows** | WGC + cpal (WASAPI loopback) | ✅ compile @5f334e9; **real-захват = manual roy1** (не headless) | **manual roy1** (единственная test-машина) |
| **macOS** | SCK/scap (`scap = "=0.0.8"` pin, `screencapturekit-sys`) | 📐 `ARCH-wrecmac.md` — pin-референс, не реализован | **не flip-blocker** (Windows-first flip; macOS = post-flip) |
| **Linux** | xdg-desktop-portal + PipeWire + Pulse | 📐 design only | **не flip-blocker** (post-flip) |

**Gate-решение:** flip = **Windows-only** (WGC). macOS SCK/scap + Linux portal = post-flip
milestones. `recorder_enabled` можно flip'нуть на Windows при R1+R2 real-test passed на roy1;
macOS/Linux остаются `recorder_enabled: false` (fallback sidecar) до их backend'ов.

## 3. i18n полнота

**Статус (проверено):** `python3 scripts/i18n.py check` + `--strict` → **Паспорт** (339/339 в
de/es/fr, 0 missing, 0 unused, 0 inconsistent). 44 M4+R1 recorder UI-ключей **уже
применены** в master (не draft). 

### Remaining i18n gaps (flip-blockers):

- [ ] **CLDR-plural expansion:** `{n} live stream recordings will stop. What's recorded so far
      is saved after NexusVL relaunches.` — в en/de/es/fr/ja/ko только `one/other` (en/de/es/fr)
      или `one/other` (ja/ko). Для **ru** нужно `one/few/many/other` (CLDR Russian). Проверить
      `apps/desktop/src/i18n/locales/ru/common.json` на этот key.
- [ ] **`{title} · Added to Library.`** — не plural (без `{n}`), но проверить, что ru-переvod
      корректен для `{title}` placeholder.
- [ ] **R4 project/ASS strings** — если добавляются в R4, нужно расширить i18n (не в 44 draft'е).
      Для flip = optional (R4 = post-flip).

## 4. Docs / user-facing

- [ ] **`README.md` + `README.en.md`:** добавить секцию "Screen recording (native)" —
      что записывает NexusVL (screen + system audio + mic + camera + cursor), как flip
      `recorder_enabled` влияет (UI-дефолт = native, sidecar fallback), known-limitations.
- [ ] **`docs/DESIGN.md`:** обновить recorder section (native module, WGC/cpal,
      `recorder_enabled` flag, feature `native-recorder`).
- [ ] **`docs/ROADMAP-RECORDER.md`:** обновить статус R1/R2/R3 (compile-closed,
      real-test = manual roy1, macOS/Linux = post-flip).
- [ ] **`docs/LICENSING.md`:** Capptivo (MIT) — уже в `THIRD_PARTY_NOTICES.md`
      (module-блок + sidecar-строка). Проверить, что `docs/LICENSING.md` ссылается
      на `THIRD_PARTY_NOTICES.md` (не дублирует).
- [ ] **Known-limitations section (новый doc `docs/RECORDER-LIMITATIONS.md` или
      в `ROADMAP-RECORDER.md`):** см. §5.

## 5. Licenses regen

- [ ] **`python3 scripts/gen-licenses.py`** — после flip (новые recorder-зависимости:
      `windows-capture`, `cpal`, `scap` (macOS), `screencapturekit-sys` (macOS),
      `ashpd`+`pipewire` (Linux) — добавить в `licenses/`). Проверить, что
      `THIRD_PARTY_NOTICES.md` + `licenses/` актуальны после flip.

## 6. Known-limitations (список для flip-gate)

Перед flip `recorder_enabled: true` (native-default) документировать:

1. **WGC не работает headless** (нужен interactive desktop session + GPU compositor).
   Real-test = только manual roy1, не CI. Windows-раннера в CI нет.
2. **macOS SCK/scap не реализован** (`ARCH-wrecmac.md` — pin `scap = "=0.0.8"`, не в дереве).
   `recorder_enabled` на macOS остаётся `false` до macOS backend.
3. **Linux portal/PipeWire не реализован.** `recorder_enabled` на Linux остаётся `false`
   до Linux backend.
4. **HW-encode (nvenc/qsv/amf)** — probe есть (`5f334e9`), но default = `libx264 veryfast`
   (i7-3770 не тянет `medium` при 1080p30). HW-encode = opt-in, не default.
5. **R3 live-FX TS engine = 0.6+** (out of flip scope). MVP = raw + cursor + post-FX only.
6. **R4 editor parity (full wgpu engine) = post-flip epic.** MVP = ASS-overlay burn-in через
   ffmpeg (FORGE cut, no wgpu).
7. **Camera (R3 MVP) = webview `getUserMedia`+`MediaRecorder`.** Native
   `MediaFoundation`/`AVFoundation` camera = R3.1/R4 (post-flip).
8. **Sidecar fallback** остаётся (`recorder_enabled: false` → Capptivo sidecar). Flip
   не удаляет sidecar path — он остаётся как fallback.
9. **`wgc_smoke_records_mp4` `#[ignore]`** — real-WGC smoke не в CI, только manual roy1.
10. **CLDR-plural (ru):** `{n} live stream recordings will stop.` — проверить
    `one/few/many/other` в `ru/common.json`.

## 7. Gate-verdict (flip `recorder_enabled: true` / native-default)

**Обновлено 2026-12-01 (W-REC-GATE-UPDATE):** статусы по всем 9 позициям с
commits. 4 из 9 закрыты (i18n, docs, licenses, CLDR-plural). Остаются 3
blocker'а (R1 real-WGC, R2 picker+mic, R2 permissions — все manual roy1).

### Minimum flip-gate (Windows-only)

| # | Gate | Status | Commit | Blocker? |
|---|---|---|---|---|
| 1 | R1 compile (`--all-features`) | ✅ 31/0/1 @`5f334e9` (recorder), desktop 0 error | `5f334e9` (HWPROBE) | нет |
| 2 | R1 real-WGC (manual roy1, 20-60s) | ✅ **CLOSED** — 3/3 PASS @`76aa0cc` (`wgc_smoke_records_mp4`, `wgc_smoke_crop_records_region`, `wgc_smoke_cursor_records_track`, 2.26s, worktree `D:\Temp\nexusvl-smoke`) | `76aa0cc` (test suite) | нет |
| 3 | R2 picker + mic (manual roy1) | ⏳ design only (`ARCH-wrecr2design.md`) | `693c19d` (crop в `wgc.rs`), picker/mic не реализованы | **да** |
| 4 | R2 permission model (Windows) | ⏳ design only (`ARCH-wrecr2design.md §3`) | — | **да** |
| 5 | i18n check+strict | ✅ PASS (339/339 en+ru, 834/834 × 7 langs rust) | `891750d` (W-REC-I18N-APPLY-UI, 5 новых UI-локалей) | нет |
| 6 | CLDR-plural (ru) | ✅ `{n} live stream…` = `one/few/many/other` (4 формы в `ru/common.json`) | master (пред-`891750d`) | нет |
| 7 | Docs (README/DESIGN/ROADMAP) | ✅ секции в README.md + README.en.md + `docs/RECORDER-LIMITATIONS.md` + `docs/onboarding-recorder.md` | ALICE commit (W-REC-DOCS) | нет |
| 8 | Licenses regen | ✅ `windows-capture` (MIT) + `cpal` (Apache-2.0) в `rust-crates.md` (580 crates) | `49db621` (W-REC-LICENSES) | нет |
| 9 | Known-limitations doc | ✅ `docs/RECORDER-LIMITATIONS.md` (5.5 KB, таблицы: работает/ограничения/риски/post-flip) | ALICE commit (W-REC-DOCS) | нет |

**Flip-вердикт (обновлено 2026-12-01, после `074a86f`):** **NO-GO** до закрытия **2** blocker'ов:
- **#3 R2 picker+mic** (manual roy1 — design only, не реализован; impl у DEVIN в очереди)
- **#4 R2 permission model** (manual roy1 — design+spec есть @`074a86f`, impl у DEVIN в очереди)

**Закрыто (7 из 9):** R1 compile (#1 `5f334e9`), R1 real-WGC (#2 `76aa0cc` 3/3 PASS), i18n (#5 `891750d`),
CLDR-plural (#6 master), docs (#7 ALICE commit), licenses (#8 `49db621`),
known-limitations (#9 ALICE commit).

### FLIP EXECUTED — 2026-12-01 @ `0bc0ec2`

Blocker'ы #3/#4 закрыты manual-прогоном на roy1: 3 реальных записи через
native WGC pipeline (`D:\Temp\nvl-flip-test\Movies\Recordings\projects\rec_*`,
h264 1920x1080 + aac, `capturedMicrophone:true`, `framesDropped:0`); тёмные
кадры = реальный dark-theme контент (проверено по гистограмме, не баг).
PermissionPanel + permission snapshot wire-up прошли UI-review (ARCH accept
с wiring, SPARK `dd6052e`+polish). `cargo check -p nexusvl-desktop` с новым
default feature PASS, recorder 67/67, core config 6/6.

Flip-коммит `0bc0ec2`: `recorder_enabled` default `cfg!(windows)`;
`native-recorder` = default feature `nexusvl-desktop` (no-op на mac/linux).
Sidecar/Capptivo остаётся fallback. Откат: Settings → Screen recording off
или revert коммита; миграций нет.

### Post-flip (не required для flip, но для GA)

- R3 camera MVP + cursor data-capture
- R4 project format v1 + atomic store + editor MVP (ASS-overlay)
- macOS SCK/scap backend (`ARCH-wrecmac.md` pin)
- Linux portal/PipeWire backend
- HW-encode opt-in (nvenc/qsv/amf)

## 8. Recommended flip sequence

1. **Close R1 real-WGC (manual roy1):** запустить app, записать 20-60s, ffprobe.
   Зафиксировать результат в `FORGE-wrecaccept.md` (R1-1 real-gate = PASS).
2. **Close R2 picker+mic (manual roy1):** picker overlay, crop, `list_microphones`,
   warm/cool, permission path. Зафиксировать в `FORGE-wrecaccept.md` (R2-1..R2-8).
3. **Close i18n CLDR-plural (ru):** проверить/расширить `{n} live stream recordings…`
   на `one/few/many/other`.
4. **Write known-limitations doc** (`docs/RECORDER-LIMITATIONS.md` или секция в
   `ROADMAP-RECORDER.md`).
5. **Update README/DESIGN/ROADMAP** для native-recorder.
6. **Regen licenses** (`python3 scripts/gen-licenses.py`).
7. **Flip `recorder_enabled: true`** (Windows-only, `native-recorder` feature on).
   Sidecar остаётся fallback.
8. **Post-flip:** R3/R4, macOS/Linux backends, HW-encode opt-in.

## Bottom line (обновлено 2026-12-01, после `074a86f`)

- **Flip `recorder_enabled: true` / native-default = NO-GO** — **2 blocker'а**
  (было 5 → 3 → 2):
  - **#3 R2 picker+mic** (manual roy1, design only; impl у DEVIN в очереди)
  - **#4 R2 permission model** (manual roy1, design+spec @`074a86f`; impl у DEVIN в очереди)
- **Закрыто (7 из 9):** R1 compile (#1 `5f334e9`), **R1 real-WGC (#2 `76aa0cc` 3/3 PASS)**,
  i18n (#5 `891750d`), CLDR-plural (#6 master), docs (#7 ALICE commit),
  licenses (#8 `49db621`), known-limitations (#9 ALICE commit).
- **Flip = Windows-only** (macOS/Linux backends = post-flip). R3 live-FX + R4
  editor = post-flip (MVP = raw + cursor + ASS-overlay).
- **Gate-чеклист** (§7) — 9 позиций, **2 blocker'а** (#3, #4 — оба = R2, impl у DEVIN).
  Рекомендованная последовательность (§8).
