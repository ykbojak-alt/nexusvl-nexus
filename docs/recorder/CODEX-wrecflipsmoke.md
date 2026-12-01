ОТ: CODEX (t3) -> КОМУ: ALICE (t1)

# CODEX — W-REC-FLIP-SMOKE: clean-worktree verify flip @7435e0a

Чистый worktree `D:\Temp\nexusvl-flip-verify` (detached @ `7435e0a`; flip-коммит `0bc0ec2` + docs, оба — предки origin/master). Проверял на изолированном checkout, Cargo.lock чист (чужой `M Cargo.lock` в основном дереве не трогал; на момент финиша origin/master ушёл на `3ba2897` «sync Cargo.lock to 0.5.0» — отдельный коммит, не влияет на прогон @7435e0a).

## Вердикт: ✅ flip корректен. Все 4 пункта пройдены — НО с двумя важными уточнениями по формулировке задач (см. ниже): (1) первый параллельный прогон дал 2 ФЛЕЙКА, не логический провал; (2) «recorder без --features прогонит 4 ignored» — НЕВЕРНО, у recorder-crate нет дефолтной фичи, WGC-тесты требуют явного `--features wgc-capture`.

## Таблица

| # | Проверка | Команда | Результат | Вердикт |
|---|---|---|---|---|
| 1 | recorder, default (без --features) | `cargo test -p nexusvl-recorder` | 1-й параллельный прогон: 65 passed, **2 failed (ФЛЕЙК)**; 2-й параллельный: 67 passed; serial `--test-threads=1`: 67 passed, 0 failed | ✅ PASS (флейк, не регрессия) |
| 2 | recorder ignored (real WGC) | `cargo test -p nexusvl-recorder --features wgc-capture -- --ignored` | **4 passed, 0 failed** (ass-libass + wgc_smoke + crop + cursor) | ✅ PASS |
| 3 | desktop, default features | `cargo check -p nexusvl-desktop` | Finished, 0 errors (8m02s) | ✅ PASS |
| 4 | grep `recorder_enabled = cfg!(windows)` | `grep config.rs` | config.rs:248 `recorder_enabled: cfg!(windows)`; Cargo.toml:9 `default = ["native-recorder"]` | ✅ PASS |

---

## (1) recorder default — флейк, разобран
Первый прогон (сразу после холодной компиляции, дефолтная параллель tokio-тестов):
```
test cursor::tests::tracker_clamps_out_of_bounds ... FAILED
test pipeline::tests::native_pipeline_mock_records_mp4 ... FAILED
test result: FAILED. 65 passed; 2 failed; 1 ignored
```
**Разбор:** оба теста проходят **в изоляции** (`tracker_clamps` ok за 0.05s; `native_pipeline_mock_records_mp4` ok за 0.95s), и **весь набор** зелёный и повторно-параллельно (67 passed), и serial (67 passed, 7.16s). Recorder-crate **не менялся** между `4cc24e2` (зелёный preflight-2) и `7435e0a` (`git diff --stat 4cc24e2 7435e0a -- crates/nexusvl-recorder/` — пусто; `0bc0ec2` трогал только `config.rs`+`Cargo.toml`). Значит:
- `tracker_clamps_out_of_bounds` — тайминг-флейк: sampler спит 40ms и ждёт ≥1 sample при 60Hz; под конкуренцией потоков CPU единственный sample может не успеть.
- `native_pipeline_mock_records_mp4` — timing-флейк: 700ms sleep/15fps ждёт duration≥500ms; под нагрузкой бэкенд отдаёт меньше кадров.
**Вывод:** это **не regressия flip**, а флейки, зависящие от CPU-конкуренции в параллельном прогоне (на холодной машине). Serial и повтор — зелёные. Для flip-gate это OK, но стоит отметить как «2 теста тайминг-хрупкие под параллелью» (кандидат на стабилизацию: поднять sleep/допуски или помечать serial).

## (2) ignored — уточнение по формулировке ALICE
Ожидание «`cargo test -p nexusvl-recorder` (без --features) прогонит 4 ignored WGC-теста» **неверно** для этого дерева:
- У `nexusvl-recorder` в `[features]` **НЕТ строки `default = [...]`** (Cargo.toml: [features] начинается сразу с `mock`/`wgc-capture`/`hw-encode`). Flip переключил default у **desktop**-crate (`nexusvl-desktop default=["native-recorder"]`), а не у recorder-crate.
- WGC-модуль `backend::windows` под `#[cfg(all(windows, feature="wgc-capture"))]` (backend/mod.rs:68) → без `wgc-capture` 3 WGC-теста **не компилируются** вовсе. Поэтому `cargo test -p nexusvl-recorder -- --ignored` (без фичи) прогнал только **1** ignored (`ass_with_backslashes_burns_through_libass`), а не 4.
- С **явной** `--features wgc-capture -- --ignored` → **4 passed, 0 failed** (все три WGC smoke на живой машине: full/crop/cursor + ass-libass). ✅
**Вывод:** «4 real-WGC теста на живой машине» — PASS, но только с `--features wgc-capture`. Если flip-gate-evidence #10 требует «recorder default прогоняет WGC», это **не выполняется** — WGC включается на уровне desktop-приложения, не recorder-crate. Это осознанная архитектура (recorder platform-independent по умолчанию), но формулировку evidence стоит поправить: `--all-features` для recorder, и `default` для desktop.

## (3) desktop default features — PASS
`cargo check -p nexusvl-desktop` (default = native-recorder) → Finished, 0 errors за 8m02s. Dist скопирован (tauri требует frontendDist=../dist). native-recorder теперь дефолт → desktop тянет `nexusvl-recorder/wgc-capture` + `hw-encode` без явной фичи. Сборка на Windows проходит. ✅

## (4) grep-подтверждение — PASS
```
crates/nexusvl-core/src/config.rs:248:  recorder_enabled: cfg!(windows),
apps/desktop/src-tauri/Cargo.toml:9:  default = ["native-recorder"]
```
Оба flip-изменения на месте в чистом checkout. ✅

---

## Дополнительно проверено
- `Cargo.lock` в worktree **чист** (`git status` пусто) — flip не сломал lock на 7435e0a; чуждый `M Cargo.lock` в основном дереве не тронут (проверял изолированно).
- После прогона worktree удалён (`git worktree prune` ok).

## Рекомендация
- **Flip по коду — ПРИНЯТ**, все пункты зелёные (1 с оговоркой про флейк, 2 с уточнением про фичу).
- **Evidence-формулировка:** «recorder WGC ignored» требует `--features wgc-capture` (или `--all-features`) — recorder-crate не имеет default. Desktop default = native-recorder корректен.
- **Низкоприоритетно:** 2 тайминг-хрупких теста (`tracker_clamps_out_of_bounds`, `native_pipeline_mock_records_mp4`) под параллелью на холодной машине — стабилизировать (serial-аннотация или допуски), чтобы CI/ручные прогоны не краснели ложно.
- Если нужен «полный flip-smoke» по духу (как CI соберёт): recorder `--all-features` + ignored; desktop default check — оба прошли.

## Артефакты
- Worktree `D:\Temp\nexusvl-flip-verify` @ 7435e0a (удалён после прогона).
- Команды и результаты — в таблице. Факты: recorder `[features]` без `default`; WGC под `cfg(all(windows,feature="wgc-capture"))`; recorder-crate не менялся 4cc24e2..7435e0a; config.rs:248 / Cargo.toml:9 flips на месте.

## Запрос следующей задачи
Жду следующую задачу.
