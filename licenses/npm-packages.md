# npm dependencies bundled into UI

Generated offline by `scripts/gen-licenses.py` (do not hand-edit): packages in `apps/desktop/package-lock.json` that are not dev dependencies, i.e. `package.json` `dependencies` and their transitive deps. Used by desktop UI (embedded in NexusVL app) and extension toolbar panel (`extension/popup/`).
Dev dependencies (TypeScript, Vite, vite-plugin-singlefile etc.) are build-time only, not in install packages, not listed. For "A OR B" licenses, NexusVL uses MIT.

| Package | Version | License | Used as | Source | Copyright |
|---|---|---|---|---|---|
| @hugeicons/core-free-icons | 4.4.0 | MIT | MIT | https://github.com/hugeicons/hugeicons | Copyright (c) 2025 Hugeicons |
| @hugeicons/react | 1.1.10 | MIT | MIT | https://github.com/hugeicons/hugeicons | Copyright (c) 2025 Hugeicons |
| @tauri-apps/api | 2.12.5 | Apache-2.0 OR MIT | MIT | https://github.com/tauri-apps/tauri | Copyright (c) 2017 - Present Tauri Apps Contributors |
| framer-motion | 14.14.0 | MIT | MIT | https://github.com/motiondivision/motion/ | Copyright (c) 2018 Framer B.V. |
| lenis | 1.3.17 | MIT | MIT | https://github.com/darkroomengineering/lenis | Copyright (c) 2024 darkroom.engineering |
| motion | 14.14.0 | MIT | MIT | https://github.com/motiondivision/motion | Copyright (c) 2024 [Motion](https://motion.dev) B.V. |
| motion-dom | 14.14.0 | MIT | MIT | https://github.com/motiondivision/motion | Copyright (c) 2024 [Motion](https://motion.dev) B.V. |
| motion-utils | 14.7.0 | MIT | MIT | https://github.com/motiondivision/motion | Copyright (c) 2024 [Motion](https://motion.dev) B.V. |
| react | 19.3.1 | MIT | MIT | https://github.com/react/react | Copyright (c) Meta Platforms, Inc. and affiliates. |
| react-dom | 19.3.1 | MIT | MIT | https://github.com/react/react | Copyright (c) Meta Platforms, Inc. and affiliates. |
| scheduler | 0.28.0 | MIT | MIT | https://github.com/react/react | Copyright (c) Meta Platforms, Inc. and affiliates. |
| sonner | 2.0.8 | MIT | MIT | https://github.com/emilkowalski/sonner | Copyright (c) 2023 Emil Kowalski |
| tslib | 2.9.1 | 0BSD | 0BSD | https://github.com/Microsoft/tslib | Copyright (c) Microsoft Corporation. |
| uqr | 0.1.3 | MIT | MIT | https://github.com/unjs/uqr | Copyright (c) Project Nayuki; Copyright (c) 2023 Anthony Fu <https://github.com/antfu> |

## MIT license text

(Copyright lines in table above)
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

## 0BSD license text

```
Copyright (c) Microsoft Corporation.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
```
