// Source page for the installer (dmg) window background (src/dmg-background/): built as a single HTML file for scripts/render-dmg-background.sh to screenshot; not shipped in the app.
// Outputs to apps/desktop/dist-dmg/ (not in the repo, listed in .gitignore).
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { viteSingleFile } from "vite-plugin-singlefile";
import { fileURLToPath } from "node:url";

const src = fileURLToPath(new URL("./src", import.meta.url));

export default defineConfig({
  root: fileURLToPath(new URL("./src/dmg-background", import.meta.url)),
  base: "./",
  plugins: [react(), viteSingleFile()],
  resolve: { alias: { "@": src } },
  clearScreen: false,
  logLevel: "warn",
  build: { outDir: fileURLToPath(new URL("./dist-dmg", import.meta.url)), emptyOutDir: true, target: "es2022", assetsInlineLimit: 100_000_000, chunkSizeWarningLimit: 100_000 },
});
