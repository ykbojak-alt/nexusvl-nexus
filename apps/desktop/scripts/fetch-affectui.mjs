// Fetch free components (MIT) from affectUI's public registry, written verbatim into src/components/ui/; sources are never modified.
// Usage: node scripts/fetch-affectui.mjs button dialog ...
// Follows registryDependencies to pull dependent components too; paid components return 401, which is reported and never fetched.
import { mkdir, writeFile, readFile } from "node:fs/promises";
import path from "node:path";

const out = path.resolve("src/components/ui");
const manifestPath = path.resolve("src/components/ui/AFFECTUI-SOURCES.json");
await mkdir(out, { recursive: true });

let manifest = {};
try {
  manifest = JSON.parse(await readFile(manifestPath, "utf8"));
} catch {}

const seen = new Set();
const failed = [];

async function pull(slug) {
  if (seen.has(slug)) return;
  seen.add(slug);
  const url = `https://www.affectui.com/r/${slug}.json`;
  const res = await fetch(url);
  if (!res.ok) {
    failed.push(`${slug} (HTTP ${res.status})`);
    return;
  }
  const item = await res.json();
  for (const f of item.files ?? []) {
    const name = path.basename(f.path);
    await writeFile(path.join(out, name), f.content);
  }
  manifest[slug] = {
    title: item.title,
    source: url,
    files: (item.files ?? []).map((f) => path.basename(f.path)),
    npmDependencies: item.dependencies ?? [],
    fetchedAt: new Date().toISOString().slice(0, 10),
    license: "MIT (affectUI: 74 items are free and open source under MIT)",
  };
  for (const dep of item.registryDependencies ?? []) {
    // A dependency may be a full URL or a short name
    const m = String(dep).match(/\/r\/([a-z0-9-]+)\.json$/);
    await pull(m ? m[1] : String(dep).replace(/^@affectui\//, ""));
  }
}

for (const slug of process.argv.slice(2)) await pull(slug);
await writeFile(manifestPath, JSON.stringify(manifest, null, 2));
console.log("Fetched:", Object.keys(manifest).length);
console.log("npm dependencies:", [...new Set(Object.values(manifest).flatMap((m) => m.npmDependencies))].join(", ") || "none");
if (failed.length) console.log("Failed to fetch:", failed.join(", "));
