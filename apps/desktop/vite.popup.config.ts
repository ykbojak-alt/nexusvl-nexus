// The browser extension's toolbar panel and the "replicate with AI into an editable project" page (ai.html): React 19 + free affectUI components, sharing components, theme.css variables and parts with the desktop app.
// The release build (npm run build:popup) outputs to extension/popup/, and the build output is committed: the extension folder can be loaded as is, with no build step.
//   - base uses a relative path (chrome-extension://<id>/popup/...); filenames are not hashed, so each build only changes files that actually changed
//   - the extension page CSP forbids inline scripts: disable the modulepreload inline patch
// The demo build (--mode mock) is bundled into a single HTML file with demo data (src/extension-popup/mock.ts), opened with ?mock in an ordinary browser for screenshots; demo data never enters the release build.
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { viteSingleFile } from "vite-plugin-singlefile";
import { fileURLToPath } from "node:url";

const src = fileURLToPath(new URL("./src", import.meta.url));

export default defineConfig(({ mode }) => ({
  root: fileURLToPath(new URL("./src/extension-popup", import.meta.url)),
  base: "./",
  plugins: [react(), ...(mode === "mock" ? [viteSingleFile()] : [])],
  resolve: { alias: { "@": src } },
  clearScreen: false,
  build:
    mode === "mock"
      ? // The demo build goes to apps/desktop/dist-popup-mock/ (not in the repo; listed in .gitignore, like dist-mock/)
        { outDir: fileURLToPath(new URL("./dist-popup-mock", import.meta.url)), emptyOutDir: true, target: "es2022", assetsInlineLimit: 100_000_000, chunkSizeWarningLimit: 100_000 }
      : {
          outDir: fileURLToPath(new URL("../../extension/popup", import.meta.url)),
          emptyOutDir: true,
          target: "es2022",
          modulePreload: { polyfill: false },
          chunkSizeWarningLimit: 1000,
          rollupOptions: {
            // Two pages: the toolbar panel (index.html) and "replicate with AI into an editable project" (ai.html, a tab inside the extension)
            input: { popup: fileURLToPath(new URL("./src/extension-popup/index.html", import.meta.url)), ai: fileURLToPath(new URL("./src/extension-popup/ai.html", import.meta.url)) },
            output: {
              entryFileNames: (c) => (c.name === "ai" ? "assets/ai.js" : "assets/popup.js"),
              // Vocabulary (src/i18n/locales/<language>/<volume>.json) gets one chunk each, named by language and volume, with the same filename on every build
              chunkFileNames: (c) => {
                const m = c.facadeModuleId?.match(/locales\/([^/]+)\/([^/]+)\.json$/);
                return m ? `assets/i18n/${m[1]}-${m[2]}.js` : "assets/[name].js";
              },
              assetFileNames: "assets/[name][extname]",
            },
          },
        },
}));
