# NexusVL Motion Spec

Rules and values for all motion in NexusVL UI. Code comments like "recipe a" / "recipe c5" refer to sections in this document.
Value sources: Emil Kowalski "Animations on the Web" curves/durations, plus frame-by-frame measurements from reference app recordings.
This doc records our own values and rationale; course exercise code is not in the repo.

## 1. Global conventions

### 1.1 Curves (CSS variables in `apps/desktop/src/theme.css` `:root`)

| Variable | Value | Use |
| --- | --- | --- |
| `--ease-out-quint` | `cubic-bezier(.23, 1, .32, 1)` | Default: enter, exit, popovers, hints |
| `--ease-out-quart` | `cubic-bezier(.165, .84, .44, 1)` | Small panels floating over content (narrow-window details card, narrow-window sidebar) |
| `--ease-out-quad` | `cubic-bezier(.25, .46, .45, .94)` | Press scale |
| `--ease-in-out-cubic` | `cubic-bezier(.645, .045, .355, 1)` | Round trips already on screen: drawing, breathing, shake |
| `--ease-height` | `cubic-bezier(.25, 1, .5, 1)` | Height changes (expand/collapse) |
| `ease` | browser built-in | Only small changes: hover, color, background, opacity |
| `linear` | | Only constant-speed things: progress bar, countdown, spinner, shimmer |

Do not use `ease-in`: it starts slow, making the moment users care about feel delayed. affectUI dialog exit uses ease-in by default; theme.css replaces it with `--ease-out-quint`.

### 1.2 Durations

| What | Duration |
| --- | --- |
| Press | 160ms, `--ease-out-quad`, `scale(.97)` (small round button `.95`, large card `.98`) |
| Hover color | 120ms `ease` (`--t-hover`, same for desktop, extension panel, injected web widgets; measured 92ms in, 100-108ms out. Sidebar/list row hover and selection are instant, no transition) |
| Tooltip | First wait 500ms, enter 160ms (affectUI default, drifts 3px from trigger side); moving to adjacent tooltip within 300ms shows immediately, no animation |
| Menu, context menu, dropdown, popover | affectUI enter: menu/context/popover 220ms (side submenu 160ms), dropdown 200ms (all in 150-250ms course range); `scale .96-.98` start, grows from trigger point. Exit disappears immediately (affectUI has no exit; shorter/simpler exit is better). Menu/dropdown item highlight follows pointer/keys instantly (affectUI default 180ms slide, disabled in theme.css) |
| Dialog | affectUI dialog enter 260ms (from 8px below + `.97`), exit 150ms (affectUI ease-in replaced by `--ease-out-quint`), overlay enter 180ms, exit 200ms; onboarding card enter 200ms (`.98`), exit 150ms. All from center (dialogs do not follow trigger point) |
| Small panel slide-in | Enter 200ms, exit 150ms |
| Height expand/collapse | 270ms / 200ms |
| Arrow rotation (section expand/collapse) | 200ms `--ease-in-out-cubic` (pure rotation uses ease-in-out, course 02/02; unified for download details, AI assistant, extension page) |
| Icon swap (pause↔resume, copy↔copied) | 100ms |
| State swap | Spring `{duration: .3, bounce: 0}` (course text/state swap value; new task entering list is still .4) |
| Cover/thumbnail loaded | 300ms `--ease-out-quint`, opacity + 3px blur (library has many images, only animate opacity); already loaded in this open session shows directly, no replay |
| Toast | Sonner default: enter 400ms `ease` (course 02/03 original value), swipeable |

UI animations generally do not exceed 300ms; longer ones need a reason (large element, long distance, or first-use guidance). Exit is shorter than enter.

### 1.3 Springs

Always `bounce: 0`, no rebound. Motion form: `{ type: "spring", duration: 0.3 | 0.4 | 0.5, bounce: 0 }`.
Only consider slight rebound when gesture carries velocity (drag release); NexusVL currently has no such case.

### 1.4 Should it move? (by frequency)

| Frequency | Approach | NexusVL examples |
| --- | --- | --- |
| Hundreds/day, keyboard-triggered | No animation | Sidebar page switch, arrow key task selection, menu/dropdown highlight, segmented control arrow keys, shortcuts, typing-driven hints |
| Dozens/day | Remove or very light (<=150ms, opacity only) | Hover, task selection changing right details (120ms fade, keyboard change is instant) |
| Occasional | Standard motion | Dialogs, menus, toasts, new task entering list, details floating card |
| Rare/first time | Can be more deliberate | Onboarding, download complete checkmark |

Progress, speed, remaining time numbers use tabular numerals only, no rolling/bouncing.

### 1.5 Reduced motion (system "Reduce Motion")

Remove movement and scale, keep opacity and color; state changes remain understandable:
- React root `<MotionConfig reducedMotion="user">`; Motion movement/scale/layout animations become fade only. It cannot control transforms written as strings: `Swap`, `IconSwap`, narrow-window floating card, clipboard card, multi-select toolbar, onboarding exit use `useReducedMotion()` to switch to fade only.
- CSS animations each have `@media (prefers-reduced-motion: reduce)`: press does not scale (affectUI button/segmented control only change duration to 1ms but still scale on press; theme.css removes scale too), progress bar jumps directly to new value, shimmer removed, breathing dot stays at representative frame, drawing shows final state directly.
- Countdown ring jumps by second: `Countdown` writes remaining seconds directly, changes at same moment as number (correct on remount, no `steps()`).
- affectUI menu/context/popover/dropdown/tooltip/dialog: affectUI itself changes to 1ms in reduced motion (tooltip becomes instant); theme.css changes to fade only with original durations (220/220/220/200/160/260ms). Dialog close is unmounted immediately by affectUI JS, disappears directly.
- Toast: Sonner disables transitions in reduced motion; theme.css adds 200ms opacity enter (position goes directly), exit still disappears directly.
- Expand/collapse (`Collapse` in `parts/index.tsx`): no height animation, only 150ms fade in/out; expanded content takes space immediately then fades in, collapsed content fades out in place then releases space.
- When system "Reduce Transparency" is enabled, glass becomes opaque background.

### 1.6 Performance

- Animate only `transform` and `opacity` (plus `clip-path`, `filter: blur` < 5px). Exceptions: sidebar width collapse (low frequency), section expand height (small content), affectUI button width on label change (built-in, see section 4), all with stated reason.
- For stable places write full `transform` string (course 04/02): `Swap`, `IconSwap`, onboarding exit, narrow-window floating card, clipboard card, multi-select toolbar. Measured Motion 14.14: without layout animation and no `onUpdate`, `x/y/scale` shorthand may run on browser; but conditions vary, elements in layout projection, `onUpdate`/`transformTemplate`, or existing `transform` can fall back to main thread (onboarding card exit `scale` measured on main thread), so do not rely on it.
- Strings should start from concrete values: shrinking from `none` to `scale(.5)`, Motion may treat start as `scale(0)` (measured first frame .098), so keep icons/cards at `scale(1)` when idle; movement from `none` to `translateY()` is fine. After animation clear `filter` to `none`, do not leave `blur(0px)` filter layer on every row.
- List rows that need layout reflow can only use Motion transforms (measured main-thread per frame); disable for >40 rows.
- Do not animate `backdrop-filter`. Do not preemptively add `will-change`.
- macOS is WKWebView (Safari kernel); blur and layout animations must be checked in real window.

## 2. CSS or Motion

Default to CSS (transitions, `@starting-style`, keyframes only for loops and one-shot things). Use Motion only when CSS cannot: true springs, list add/remove reflow, exit on unmount, height to `auto`.
Browser extension web-injected widgets are all CSS (no extra React per page).

## 3. Per-area behavior

**a. Sidebar**: page switch no animation (hundreds/day). Hover/selection instant. Collapse/expand: width 250ms `ease`; narrow window sidebar becomes overlay, slides from left 200ms `--ease-out-quart`, exits 150ms, overlay same in/out (200ms/150ms, opacity only, `ease`).

**b. Paste link input**: focus ring 120ms `ease` (`--t-hover`). Recognized link type changes instantly (follows typing, no animation). Spinner appears only after 300ms probing; no flash under 300ms.

**c. Download list**
- c1 New task: enter opacity + from 8px above, spring 0.4s; other rows reflow simultaneously (>40 rows disables layout animation). No enter animation on tab switch or initial open.
- c3 Cancel/remove: opacity + `scale .95`, 150ms, other rows collapse simultaneously.
- c4 Move up/down queue: layout animation (spring).
- c5 Progress bar: `clip-path` fill, `linear`, transition duration equals backend progress interval (yt-dlp 250ms, M3U8 400ms, aria2 1s), looks constant speed; no replay from 0 on appear. Unknown total size shows shimmer (1.1s move + 0.4s pause).
- c6 Speed/remaining time: no animation, tabular numerals only.
- c7 Pause↔resume: icon exit-then-enter, `scale .5` + 4px blur, 100ms.
- Status block (probing → quality select → progress → done/failed): new enters from 8px above + 4px blur, old exits downward, spring 0.3s (full transform string, clear filter after). States with progress bar (downloading, paused, queued, processing) do not play swap. Probing line "Probing video info..." uses `cp-wait` shimmer (same as m). Recording-live red dot is static.

**d. Quality and countdown**: segmented control mouse click uses affectUI slide (measured same control slides; slider sides move separately, target side 270ms, other 400ms, `--ease-out-quint`; hold scales slider to .97); arrow/Home/End changes are instant. "Auto-select in N seconds" ring is `linear`, duration equals remaining seconds; in reduced motion jumps by second, same moment as number.

**e. Right details**: task selection cross-fades 120ms opacity, no movement/scale; keyboard selection is instant. Step timeline: draw line/checkmark only when user watches it advance in details (circle 250ms, check 200ms starting 150ms late, `--ease-in-out-cubic`); already-complete steps on open show final state directly. In-progress step is breathing dot (opacity .45↔1, 1s round trip). Section expand/collapse 270ms/200ms, arrow rotates 200ms `--ease-in-out-cubic`. Cover loaded in this open session shows directly on task switch, no replay with card. Narrow-window details floating card: slides from right 200ms `--ease-out-quart`, exits 150ms.

**f. Menus, dropdowns, tooltips, popovers**: affectUI enter, all grow from trigger point (`transform-origin` follows direction), menu items do not stagger; exit disappears immediately. Highlight follows mouse/keys instantly (affectUI 180ms slide disabled in theme.css). Reduced motion fades only (see 1.5).

**g. Dialogs**: affectUI enter (260ms, from 8px below + .97); exit 150ms, affectUI ease-in changed to ease-out (theme.css; works in Chrome and WebKit). Overlay is mid-gray wash (`--scrim`), not darkening, no overlay blur animation. Reduced motion fade only, close disappears immediately. Sign-in window is separate system window; appearance/disappearance handled by system.

**h. Toasts and clipboard hint**: toasts use Sonner default motion (enter 400ms `ease`, interruptible, pause on hover, swipeable; reduced motion 200ms opacity fade only). Toasts are in browser top layer, visible above settings dialog etc. (visible, not clickable through modal constraints as designed). Clipboard hint card: enter 200ms, exit 150ms, same direction, no bounce; new copied link replaces text in place (150ms fade), no replay enter; auto-dismiss after 15s, no dismiss while hovered.

**i. Onboarding**: first use, can be more deliberate, still no rebound. Card enter 200ms (`.98` start, CSS), close 150ms (`.98` + fade, full transform string). Page flip is 300ms blur cross-fade (movement has direction); page dots 150ms. Illustration idle animation only in onboarding, no infinite loops in persistent UI.

**j. Library**: card hover shows border only (opacity 120ms), no lift/scale; press `scale(.98)`. Filter/sort/search no animation. Thumbnail first load fades in 300ms (many images in grid, opacity only); already loaded in this open session shows directly, no replay on filter/item change. Trim filmstrip: frame fades in from cover 300ms when ready, same item does not replay. Filmstrip drag is 1:1 with finger, no easing.
"Organize with AI" dialog (low frequency): description/organizing/result steps swap with `Swap` (spring 0.3s), content height changes 270ms `--ease-height` (course 03/05 multi-step height animation: measure inner layer, no fixed height);
removing/merging a category row fades out 150ms and scales to .95, other rows collapse simultaneously (same as c3). Reduced motion fade only, height direct. Sidebar "Categories" rows behave like navigation: hover/selection instant, filtering by category no animation (same as "filter no animation").

**k. AI assistant page**: connection status dot breathes only when "Connecting"; connected/disconnected are static; color change 120ms `ease`. New call records fade in only, no movement/no stagger; do not change scroll position when user is scrolling up.

**l. Browser extension**: web-injected buttons/menus/progress cards are pure CSS, only `transform`/`opacity`, in Shadow DOM. Video button: appears after 100ms hover dwell, 150ms appear/100ms disappear, grows from corner. Quality menu enter 200ms, exit 150ms; keyboard open/close no animation. Progress card comes from bottom 200ms `--ease-out-quart`, exit 150ms, other cards collapse simultaneously. Hover color 120ms (same value as desktop). Toolbar panel no open animation (browser-drawn window, high-frequency open).
Download button placed in site action bar: always in bar, no enter animation; hover color 120ms `ease`, only on devices with mouse (`hover: hover` and `pointer: fine`); press follows site behavior (YouTube press darkens background, no scale).
Menu grows from button (`transform-origin` follows button: left-side button from top-left, X/RedNote from top-right, Shorts from left of button).
Icon swap (download → progress ring → downloaded) only after user clicks download: 100ms, new icon `scale .5` + 4px blur enters (same as c7); "downloaded" found on page load swaps directly, no bounce.
Progress ring fill 900ms `linear` (same as poll interval, same as c5). Reduced motion: icon fade only, progress ring breathing dot static.
TikTok/Douyin/Instagram/Facebook column/row buttons: hover and menu-open fade whole button to 0.75, 120ms `ease` (these sites' own buttons also only fade slightly, no color/bg change), only on mouse devices.

**m. Status feedback**: success checkmark see e; failure is static, no flash; if user retries and fails again shake once (decreasing amplitude, alternating sign, ~300ms); needs sign-in/needs verification static, no loop; spinner appears only after waiting >300ms. Waiting states with text and no progress number (probing video info, AI call in progress, checking subtitles, loading more) do not show spinner; text shimmers: affectUI `ShimmerText` + `cp-wait`, one cycle 2.7s, first 21% linear sweep, rest pause (measured 2.745s/cycle, 344pt/s), also appears only after 300ms (download list "Probing video info..." is this row state text, present from start; probing usually takes >1s), no shimmer in reduced motion.

## 4. Intentional deviations

Cases that differ from section 1 general rules but are kept with reason (measured in 2026-11-24 full-app review):

| Where | Current | Why kept |
| --- | --- | --- |
| New task entering list, other rows reflow (Downloads, AI call records, extension page, presets) | Spring 0.4s, main-thread per frame | Layout reflow can only use Motion transforms; whole-row wide, other rows move ~110px; course allows longer for large elements/long distance; disabled >40 rows |
| affectUI button label change (e.g. "Export clip - 1 min 29 s" → "Exporting") | Width 480ms, `cubic-bezier(.25, 1, .5, 1)` (JS WAAPI) | affectUI built-in, not changed in source/theme.css cannot control; curve is steep, measured 96ms halfway, 229ms at 90%; just one button; no motion in reduced motion |
| Segmented control mouse click | Trailing slider side 400ms | affectUI built-in, slide kept by plan; target side 270ms arrives first, 90% at 132-182ms; arrow keys already instant |
| Sidebar collapse, section expand, page dots, "Organize with AI" dialog step change | Animate width/height | Low frequency, few child elements (course 07/02 similar tradeoff; dialog step change follows course 03/05) |
| Onboarding page flip 300ms, still 430ms | Over 300ms | First use, course allows more deliberate motion |
| affectUI menu keyboard open | Also plays 220ms enter | At most a few times/day; affectUI has no keyboard/mouse distinction attribute; extension custom menus already distinguish |
| Library move to trash | Card disappears directly, other cards reflow directly | Grid may have hundreds of cards, layout reflow all main thread; "Moved to trash - Undo" toast explains what happened |

- Window buttons (Windows/Linux custom minimize/maximize/close) do not scale on press, only change background: system window buttons do not scale; Windows buttons touch window edge, scaling would expose gap (2026-11-24).

### 4.1 Mobile (2026-11-25)

Mobile apps (`apps/ios`, `apps/android`) follow this doc's values, mapped to SwiftUI springs and Compose `spring` / `tween`; review record in maintainer local `work/mobile/motion-review.md`. Intentional deviations:

| Where | Current | Why kept |
| --- | --- | --- |
| Android cancel/remove download task | Fade out 150ms only, no iOS `scale .95` | List row enter/exit handled by Compose `animateItem`, which controls opacity and reflow only, not scale; not worth bypassing for low-frequency action |
| Android system "Remove animations" | All animations jump to final state, no fade | Android setting sets animation duration scale to 0, Compose follows it; app follows system semantics, does not force fade (iOS "Reduce Motion" still fades only) |
