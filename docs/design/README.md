# NexusVL UI Spec (v2: Light Glass)

The current desktop UI, extension web components, and toolbar panel follow this spec. Finalized 2026-11-23; replaces the v1 design handoff (v1 files removed, available in git history).
Colors, radii, and shadows are defined as CSS variables in `apps/desktop/src/theme.css` `:root`; change values there. Motion rules/values are in `docs/MOTION.md`.

![Downloads](../../screenshots/downloads.png)

## 1. Rules

1. **Neutral near-white, no warm beige.** Surfaces/panels are neutral gray-white (sidebar `#ebebeb`, main area `#f7f7f7`, card white). "Warmth" is a feeling (friendly, soft), not a color tint.
2. **Light glass only for elements floating above content**: top bar (list scrolls under it), bottom input bar, clipboard link hint, menus, dropdowns, context menus, popovers, toasts, multi-select toolbar, extension web buttons/menus/progress cards. Content itself (lists, cards, body, details) is opaque.
3. **Only one accent color**: blue `#007aff`, used only for progress bars, focus rings, selected radio dots, unread dots, links. Primary button is near-black capsule, not blue.
4. **Status colors only on small icons/text**: no large colored background blocks, no status badges next to titles. Status row is light gray well + colored small icon + right-side next action button.
5. **Sans-serif only**: Geist + PingFang/system sans. No serif fonts.
6. **Use real images**: onboarding and empty states use real product screenshots or open movie stills, no gradient blocks/decorative icons.
7. **Keep the original logo** (see section 6).

References were measured from real app recordings (Perplexity Computer Mac layout/texture, ChatGPT/Gemini iOS floating glass controls). When in conflict with motion course rules, motion rules win.

## 2. Colors

| Variable | Value | Use |
|---|---|---|
| `--side` | `#ebebeb` | Sidebar (opaque, no transparent window) |
| `--main` | `#f7f7f7` | Main panel (12px radius, inset in window) |
| `--card` | `#ffffff` | Cards, floating cards, inputs |
| `--well` | `#f3f3f3` | Inset surface (status row, segmented control base) |
| `--hover` / `--select` | `rgba(0,0,0,.045)` / `rgba(0,0,0,.065)` | Hover/selected background |
| `--line` / `--line-2` | `rgba(0,0,0,.07)` / `rgba(0,0,0,.12)` | Dividers, borders |
| `--ink` | `#171717` | Body/title text |
| `--ink-2` | `#525252` | Secondary text |
| `--ink-3` | `#8b8b8b` | Meta text |
| `--ink-4` | `#b4b4b4` | Placeholder/disabled |
| `--accent` | `#007aff` (text `--accent-ink` `#0066d6`, light bg `rgba(0,122,255,.1)`) | Only accent color |
| `--ok` | `#1f8f50` | Success (small icon) |
| `--warn` | `#c2660a` | Needs sign-in/verification (small icon) |
| `--err` | `#d6382a` | Failure (small icon) |
| `--scrim` | `rgba(140,140,140,.5)` | Dialog overlay: mid-gray wash (compresses `#f7f7f7` to ~`#c1c1c1`), not darkening |
| `--glass-dark` | `rgba(26,26,28,.8)` | Dark toast (white text, embedded button `rgba(255,255,255,.14)`) |

## 3. Light glass

- Base: `--glass` `rgba(255,255,255,.68)` (on main area `--glass-main` `rgba(247,247,247,.74)`, stronger `--glass-strong` `rgba(255,255,255,.82)`).
- Backdrop blur: `backdrop-filter: blur(24px) saturate(1.8)` (`--glass-blur`).
- Bright edge: inner 0.5px white edge (`--glass-edge`).
- Shadow: large and soft, `0 0 0 .5px rgba(0,0,0,.08), 0 2px 6px rgba(0,0,0,.04), 0 12px 32px -10px rgba(0,0,0,.16)` (`--glass-shadow`).
- When system "Reduce Transparency" is enabled, glass becomes opaque background (white / `#f7f7f7` / `#1c1c1e`).
- Do not animate `backdrop-filter` (performance in Safari/WebKit). On macOS this is WKWebView; glass appearance must be checked in real window, headless screenshots may not render blur.

## 4. Shapes and shadows

| What | Radius |
|---|---|
| Card | 14px (`--r-lg`) |
| Floating card (right details), menu | 16px (`--r-xl`) |
| Input, dialog | 20px (`--r-2xl`) |
| Small controls | 8px, 10px (`--r-sm`, `--r-md`) |
| Primary buttons in dialogs/onboarding | Capsule |

| Shadow | Value | Use |
|---|---|---|
| `--sh-card` | `0 0 0 .5px rgba(0,0,0,.08), 0 1px 2px rgba(0,0,0,.04)` | List cards |
| `--sh-float` | `0 0 0 .5px rgba(0,0,0,.07), 0 4px 12px -2px rgba(0,0,0,.05), 0 18px 44px -16px rgba(0,0,0,.16)` | Floating cards |
| `--sh-dialog` | `0 0 0 .5px rgba(0,0,0,.08), 0 24px 70px -16px rgba(0,0,0,.3), 0 8px 20px -8px rgba(0,0,0,.1)` | Dialogs |

## 5. Typography

- Font: `Geist, "PingFang SC", "Hiragino Sans GB", "Noto Sans SC", system-ui, sans-serif`; mono `"Geist Mono"`. Geist font files are bundled with app and extension (OFL 1.1).
- Sizes: body 13.5px; meta 12-12.5px; page title 15px/600; onboarding title 24px/600.
- Progress/speed/remaining time/duration use tabular numbers (`font-variant-numeric: tabular-nums`), no rolling/bouncing.
- CJK spacing helper `cjk()` in `apps/desktop/src/lib/format.ts` is legacy; with English source strings, normal spacing rules apply.

## 6. Logo

Black rounded square (vertical gradient `#2e2e30` to `#0e0e0f`, logo texture, not "gradient hero") with a white viewfinder and center dot, next to bold sans wordmark "NexusVL".
App icon (`apps/desktop/src-tauri/icons/`), extension icon (`extension/icons/`), and UI logo (`apps/desktop/src/parts/index.tsx` `NexusVLLogo`) use the same mark.
Do not replace with line icon, do not pair with serif.

## 7. Layout

- **Window shell**: left opaque gray sidebar (logo, search, nav "Downloads / Library / AI assistant / Browser extension", in-progress, found in browser (recent 3 videos/sounds, right side "All N"), presets, getting started checklist, AI assistant status (only "Connected / N connected / Not connected / Off", no names)), right inset large-radius main panel. Traffic lights and main top bar align. Window min 640x560; below 900px main width right details become floating card; narrower makes sidebar overlay.
- **Downloads page**: empty state centered logo + "Paste a link to start downloading" + input + a few tryable links (`screenshots/empty.png`). When tasks exist, input floats at bottom (glass), list scrolls under it; clipboard link hint sits above input. Top bar: page title + In progress / Completed / Failed + two circular buttons (Pause all, More). Right details is a floating card with collapsible sections (progress, quality, save as, download history).
- **Library**: grid cards (thumbnail, title, source, format, time), type segment, search, filter; right details (preview, actions, info, tags, tools: Convert / Subtitles / Trim) (`screenshots/library.jpg`).
- **Settings**: system-settings-like groups, white cards with row items (`screenshots/settings.png`).
- **Onboarding**: card dialog, top half open movie still + real NexusVL UI fragments, bottom title/lead/three points/one action row (`screenshots/onboarding.jpg`).
- **AI assistant page, Browser extension page**: same top bar, white card groups, right column (`screenshots/agent.png`, `screenshots/extension.png`).
- **Sign-in window**: separate system window, top NexusVL white toolbar (lock + current host + one sentence + Cancel/Done), middle is website login page, bottom note row. Toolbar is not glass: website is another native webview.
- **Browser extension**: web button group/quality menu/progress card are light glass (pure CSS, in Shadow DOM, no effect on page); quality menu lists resolution, format, size and "Recommended". Toolbar panel lists videos/sounds/images found on page, per-item progress, "Downloaded", and three toggles below (`screenshots/popup.png`).

## 8. Component sources

- affectUI free components (MIT): buttons, icon buttons, segmented controls, dropdown menus, context menus, tooltips, popovers, dialogs, switches, selects, checkboxes, text fields, spinners, shimmer text, etc. Source copied into `apps/desktop/src/components/ui/` (`AFFECTUI-SOURCES.json` records origin), only content/props changed; colors/curves unified through `--aui-*` variables bridged in theme.css. Where built-in motion conflicts with this spec/`docs/MOTION.md`, override in theme.css from outside. affectUI Pro/paid libs are reference only.
- Sonner (MIT): toasts. Hugeicons Free (MIT): icons.
- Custom (`apps/desktop/src/parts/index.tsx`, etc.): logo, window shell/sidebar, input shell, progress bar, countdown ring, step timeline, state swap, onboarding card shell, extension injected web widgets.

## 9. Do not do

Sky or any colored backdrop, gradient hero with glass square in middle, warm beige background + dark teal accent, large serif titles, large colored status cards, status badges next to titles, multiple solid primary buttons side by side, decorative icon for every title, infinite loop animations in persistent UI, animating `backdrop-filter`.