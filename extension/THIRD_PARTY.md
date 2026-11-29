# Third-party code and fonts in the extension

The NexusVL browser extension itself is licensed AGPL-3.0-or-later (see repository root `LICENSE`). The extension folder also includes these open-source components:

| Used in | Name and version | License | Copyright | Source |
|---|---|---|---|---|
| Toolbar panel `popup/assets/popup.js` (build artifact) | React, React DOM 19.3.1, scheduler 0.28.0 | MIT | Meta Platforms, Inc. and affiliates | https://github.com/facebook/react |
| Toolbar panel | affectUI free components (Button, Icon Button, Segmented Control, Dropdown Menu, Switch, Tooltip, Spinner, Empty State), source copied into `apps/desktop/src/components/ui/` | MIT | affectUI | https://www.affectui.com |
| Toolbar panel and web widget icons `lib/kit.js`, `lib/xcard.js` | Hugeicons Free (@hugeicons/core-free-icons 4.4.0, @hugeicons/react 1.1.10) | MIT | 2025 Hugeicons | https://hugeicons.com |
| Toolbar panel (small bridge code shared with desktop) | @tauri-apps/api 2.12.5 | MIT or Apache-2.0 | 2017 - Present Tauri Apps Contributors | https://github.com/tauri-apps/tauri |
| Fonts `fonts/`, `popup/assets/*.woff2` | Geist, Geist Mono | SIL Open Font License 1.1 (full text `fonts/OFL.txt`) | The Geist Project Authors (Vercel) | https://github.com/vercel/geist-font |

Panel source is in `apps/desktop/src/extension-popup/`, built to `popup/` with `npm run build:popup` (in `apps/desktop`).

## MIT license text (used by React, affectUI, Hugeicons, @tauri-apps/api; copyright lines above)

```
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Geist font license full text: https://github.com/vercel/geist-font/blob/main/OFL.txt
