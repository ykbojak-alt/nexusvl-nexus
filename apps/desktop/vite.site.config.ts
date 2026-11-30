// The marketing landing page (src/site/): shares theme.css variables, free affectUI components, parts and the App vocabulary with the desktop app; not shipped in the app.
// npm run dev:site to preview locally; npm run build:site outputs to apps/desktop/dist-site/ (not in the repo, listed in .gitignore), and the whole folder can be dropped onto static hosting as is.
// Two extra things (the two small plugins below):
// - Multi-language: one page each for the root address and every language (/zh-cn/, /en/, ...), each with its own title, description and <html lang>, cross-linking the other languages for search engines;
//   the page content is the same and is rendered after opening according to the language in the URL (src/site/i18n.ts).
// - Demo: "interface overview" embeds the App demo build (the dist-mock/index.html produced by npm run build:mock), published at /demo/; the dev server also serves it at /demo/ locally.
// In addition, the build and dev-server start ask GitHub once for the latest installer and write it into the page (__CAPTAE_RELEASE__, used by the download list at the bottom, see src/site/download.tsx).
// A GITHUB_TOKEN in the environment is used if present (unauthenticated requests are limited to 60 per hour per IP); if it fails it only warns, the build is not interrupted, and the browser asks again after the page opens.
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { zhCN } from "./src/site/copy";
import { fetchLatestRelease, installersOf, LATEST_API } from "./src/site/release";

const src = fileURLToPath(new URL("./src", import.meta.url));
const out = fileURLToPath(new URL("./dist-site", import.meta.url));
const demoHtml = fileURLToPath(new URL("./dist-mock/index.html", import.meta.url));
const SITE = "https://nexusvl.app";
// Same as the App languages (LANGS in src/i18n/index.ts)
const LANGS = ["zh-CN", "zh-TW", "en", "ja", "ko", "de", "es", "fr"];
const slug = (l: string) => l.toLowerCase();

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const metaOf = (l: string): { title: string; description: string } =>
  l === "zh-CN" ? zhCN.meta : JSON.parse(readFileSync(join(src, "site/locales", `${l}.json`), "utf8")).meta;

function localized(): Plugin {
  return {
    name: "nexusvl-site-langs",
    apply: "build",
    closeBundle() {
      const base = readFileSync(join(out, "index.html"), "utf8");
      const alternates = [...LANGS.map((l) => `<link rel="alternate" hreflang="${l}" href="${SITE}/${slug(l)}/" />`), `<link rel="alternate" hreflang="x-default" href="${SITE}/" />`].join("\n    ");
      const page = (l: string, canonical: string) => {
        const m = metaOf(l);
        return base
          .replace(/<html lang="[^"]*">/, `<html lang="${l}">`)
          .replace(/<title>.*?<\/title>/, `<title>${esc(m.title)}</title>`)
          .replace(/<meta name="description" content=".*?" \/>/, `<meta name="description" content="${esc(m.description)}" />`)
          .replace("</head>", `    <link rel="canonical" href="${canonical}" />\n    ${alternates}\n  </head>`);
      };
      for (const l of LANGS) {
        mkdirSync(join(out, slug(l)), { recursive: true });
        writeFileSync(join(out, slug(l), "index.html"), page(l, `${SITE}/${slug(l)}/`));
      }
      // Root address: after opening, switch to /<language>/ based on the browser language; the static title and description use English
      writeFileSync(join(out, "index.html"), page("en", `${SITE}/`));
    },
  };
}

function demo(): Plugin {
  const need = () => {
    if (!existsSync(demoHtml)) throw new Error("No demo build: run npm run build:mock in apps/desktop first");
  };
  return {
    name: "nexusvl-site-demo",
    configureServer(server) {
      server.middlewares.use("/demo", (req, res, next) => {
        if (req.url && req.url !== "/" && !req.url.startsWith("/?")) return next();
        need();
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(readFileSync(demoHtml));
      });
    },
    closeBundle() {
      need();
      mkdirSync(join(out, "demo"), { recursive: true });
      copyFileSync(demoHtml, join(out, "demo", "index.html"));
    },
  };
}

/** Ask once at build time for the latest release; returns null and says so in the terminal if it fails */
async function latestRelease() {
  const token = process.env.GITHUB_TOKEN;
  const r = await fetchLatestRelease({ headers: token ? { Authorization: `Bearer ${token}` } : {}, signal: AbortSignal.timeout(15_000) });
  if (r) console.log(`[nexusvl-site] download list uses ${r.tag}: ${installersOf(r).map((x) => x.name).join(", ")}`);
  else console.warn(`[nexusvl-site] could not fetch the latest GitHub release (${LATEST_API}); the download list in the page will have to wait for the browser to fetch it`);
  return r;
}

export default defineConfig(async () => ({
  root: fileURLToPath(new URL("./src/site", import.meta.url)),
  base: "/",
  plugins: [react(), localized(), demo()],
  define: { __CAPTAE_RELEASE__: JSON.stringify(await latestRelease()) },
  resolve: { alias: { "@": src } },
  clearScreen: false,
  // fsevents install scripts are skipped when dependencies are installed locally, so the dev server never sees file changes (the page stays stale after a code change): poll every 0.3s instead
  server: { port: 5181, watch: { usePolling: true, interval: 300 } },
  build: {
    outDir: out,
    emptyOutDir: true,
    target: "es2022",
    chunkSizeWarningLimit: 1000,
  },
}));
