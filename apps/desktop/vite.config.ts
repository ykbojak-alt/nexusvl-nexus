// NexusVL desktop UI: React 19 + Vite.
// The release build (npm run build) outputs to dist/, which Tauri embeds into the installer;
// the demo build (npm run build:mock) outputs to dist-mock/ as a single HTML file with a demo backend (src/dev/),
// opened from file:// in headless Chrome for screenshot checks (demo backend options in section 9 of docs/DESIGN.md). The demo backend never enters the release build.
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { viteSingleFile } from "vite-plugin-singlefile";
import { fileURLToPath } from "node:url";

export default defineConfig(({ mode }) => ({
  plugins: [react(), ...(mode === "mock" ? [viteSingleFile()] : [])],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  clearScreen: false,
  server: { port: 5199, strictPort: true },
  build:
    mode === "mock"
      ? { outDir: "dist-mock", target: "safari16", assetsInlineLimit: 100_000_000, chunkSizeWarningLimit: 100_000 }
      : { outDir: "dist", target: "safari16", chunkSizeWarningLimit: 2000 },
}));
