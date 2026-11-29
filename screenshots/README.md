# Screenshots

Demo screenshots of the current (v2) UI. The UI code is the same as release; data comes from the demo backend (`apps/desktop/src/dev/mock*.ts`), not real download history.
Captured 2026-11-24, window 1440x900 (extension panel 372 wide), 2x, rendered with "Reduce Motion" (screenshots show settled motion state).

| File | View | Demo URL |
|---|---|---|
| `downloads.png` | Downloads: probing, quality selection with countdown, downloading, queued, paused; details floating card on right | `index.html?mock&still#/downloads` |
| `empty.png` | First open: centered logo, input, and a few tryable links | `index.html?mock=empty&still` |
| `library.jpg` | Library: grid, type segment, search; right details and tools (Convert, Subtitles, Trim) | `index.html?mock&still#/library` |
| `settings.png` | Settings: Downloads, Signed-in sites | `index.html?mock&still&open=settings` |
| `onboarding.jpg` | Onboarding page 1 | `index.html?mock&still&open=onboarding` |
| `agent.png` | AI assistant page: connection status, one-click config write, call history, presets | `index.html?mock&still#/agent` |
| `extension.png` | Browser extension page: browser registration and connection status | `index.html?mock&still#/extension` |
| `popup.png` | Browser extension toolbar panel | Extension panel demo `index.html?mock&still&scene=design` |

How to recapture: in `apps/desktop`, run `npx vite build --mode mock --outDir <dir>` (extension panel: `npx vite build -c vite.popup.config.ts --mode mock`),
open the URLs above in headless Chrome and screenshot (`--force-prefers-reduced-motion`, wait 3-4s for demo data). URL params are documented at top of `apps/desktop/src/dev/mock.ts`.

Video stills in screenshots are from Blender Foundation open movies (*Big Buck Bunny*, *Sintel*, *Tears of Steel*, *Elephants Dream*),
licensed CC BY 3.0 (*Elephants Dream* is CC BY 2.5), see `apps/desktop/src/dev/img/CREDITS.md`.
