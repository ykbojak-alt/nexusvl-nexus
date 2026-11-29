# NexusVL - AI assistant project notes

Read `HANDOFF.md` (handoff) and `docs/DESIGN.md` (design/architecture) first. Before UI changes, read `docs/design/README.md` (visual spec). Before adding/changing motion, read `docs/MOTION.md`. Before adding/changing user-facing text, read `docs/I18N.md` (i18n model: English source strings in code, wrapped with `t()` / `tr!` / `tr()`).

## Testing and runtime rules

- Build dev desktop with a separate identifier (`TAURI_CONFIG='{"identifier":"app.nexusvl.dev"}' cargo build -p nexusvl-desktop`) and always set `CAPTAE_HOME=<test-dir>` before running. Otherwise it may attach to the running NexusVL instance, read/write production data, or change browser extension host registration. See `docs/DESIGN.md` section 11.
- In test data dir `data/settings.json`, set `"autoUpdate": false`; when testing "Send to AI", set `CAPTAE_TEST_NO_CLIPBOARD=1` to avoid touching system clipboard.
- After UI changes run `npx tsc --noEmit -p .` and demo build; after extension toolbar panel changes run `npm run build:popup` (commit `extension/popup/` artifact).
- After changes to extension site modules (`extension/lib/sites/`) or subtitle language codes (`extension/lib/subs.js`) run `node --test scripts/test-extension.mjs`; run `node --check` on extension JS files.
- After user-facing text changes run `python3 scripts/i18n.py check` (English keys must be complete); before release run `python3 scripts/i18n.py check --strict` (all languages complete).
- README has `README.md` and `README.en.md`; keep them in sync when changing one (UI names follow `docs/I18N.md` terminology).
- Windows/Linux (`docs/DESIGN.md` section 14): after Rust changes run `cargo check --target x86_64-pc-windows-gnu -p nexusvl-core -p nexusvl-cli -p nexusvl-desktop --tests` and Ubuntu 22.04 Docker `cargo test`; real window/installer/extension host checks must be done on real Windows/Linux VMs, not on macOS dev machine. Packaging: `scripts/build-release-windows.ps1` (Windows), `scripts/build-release-linux.sh` (Ubuntu 22.04).
- In-app updates (`docs/DESIGN.md` section 15): signing private key `keys/updater.key` (password in maintainer keychain) is used only on maintainer Mac, never in CI. For update testing, point update URL to local test service; test builds must still set `CAPTAE_HOME`; never let test builds use production update URL.
- After dependency changes run `python3 scripts/gen-licenses.py` to update `licenses/`; package with `scripts/build-release.sh` (strips local paths at build time, runs `scripts/check-bundle.sh` at end).

## UI libraries

<!-- Library choice is decided by user; ask before adding/changing libraries. -->
NexusVL is open source (AGPL-3.0-or-later, roadmap see `docs/LICENSING.md`) and uses only free open-source parts of libraries. Paid parts (affectUI Pro, HeroUI Pro, React Bits Pro, BoardUI Pro) are reference-only, not committed.
- affectUI free components (MIT): primary. Buttons, menus, dialogs, forms, segmented controls, tooltips, etc.
- HeroUI open-source (`@heroui/react`, MIT): add only when needed for basics missing in affectUI free set
- Sonner (MIT): toast
- React Bits, BoardUI: only open-source free parts, verify license before use
- 2026-11-23: user approved open-source libraries as needed
- Mobile (`apps/ios`, `apps/android`, native SwiftUI + Compose selected 2026-11-24): React libraries above do not apply. iOS uses system controls and system Liquid Glass only.
