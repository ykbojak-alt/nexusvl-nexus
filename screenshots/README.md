# Screenshots

Demo screenshots of the current (v2) UI. The UI code is the same as release; data comes from the demo backend (`apps/desktop/src/dev/mock*.ts`), not real download history.
Captured 2026-11-30, window 1440x900 (extension panel 372 wide), rendered with "Reduce Motion" (screenshots show settled motion state).

| File | View | Demo URL |
|---|---|---|
| `downloads.png` | Downloads: probing, quality selection with countdown, downloading, queued, paused; details floating card on right | `index.html?mock&still#/downloads` |
| `empty.png` | First open: centered logo, input, and a few tryable links | `index.html?mock=empty&still` |
| `library.jpg` | Library: grid, type segment, search; right details and tools (Convert, Subtitles, Trim) | `index.html?mock&still#/library` |
| `generate.png` | Generate: prompt field, four selectors (model, resolution, duration, steps) with a rough time estimate | `index.html?mock&still#/generate` |
| `settings.png` | Settings: Downloads, Signed-in sites | `index.html?mock&still&open=settings` |
| `onboarding.jpg` | Onboarding page 1 | `index.html?mock&still&open=onboarding` |
| `agent.png` | AI assistant page: connection status, one-click config write, call history, presets | `index.html?mock&still#/agent` |
| `extension.png` | Browser extension page: browser registration and connection status | `index.html?mock&still#/extension` |
| `popup.png` | Browser extension toolbar panel | Popup demo `index.html?mock&still&scene=design` |

How to recapture: in `apps/desktop`, the desktop UI uses `npx vite build --mode mock --outDir <dir>`, the toolbar panel uses `npx vite build -c vite.popup.config.ts --mode mock` (`dist-popup-mock/`).
Open the URLs above in headless Chrome and screenshot (`--force-prefers-reduced-motion`, wait 3-4s for demo data). URL params are documented at top of `apps/desktop/src/dev/mock.ts`.

Video stills in screenshots are from Blender Foundation open movies (*Big Buck Bunny*, *Sintel*, *Tears of Steel*, *Elephants Dream*),
licensed CC BY 3.0 (*Elephants Dream* is CC BY 2.5), see `apps/desktop/src/dev/img/CREDITS.md`.
