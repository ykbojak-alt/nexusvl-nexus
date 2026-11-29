


import { GITHUB_REPO, RELEASES } from "./copy";

export type Os = "mac" | "win" | "linux";
export type Arch = "arm64" | "x64";
export type Format = "dmg" | "exe" | "msi" | "deb" | "rpm" | "appimage";

export type Asset = { name: string; size: number; url: string };
export type Release = { tag: string; published: string; page: string; assets: Asset[] };
export type Installer = Asset & { os: Os; arch: Arch | null; format: Format };


export const LATEST_API = `https://api.github.com/repos/${GITHUB_REPO}/releases/latest`;


export function parseRelease(j: unknown): Release | null {
  const r = j as { tag_name?: unknown; published_at?: unknown; html_url?: unknown; assets?: unknown } | null;
  if (!r || typeof r.tag_name !== "string" || !Array.isArray(r.assets)) return null;
  const assets: Asset[] = [];
  for (const a of r.assets as { name?: unknown; size?: unknown; browser_download_url?: unknown }[]) {
    if (typeof a?.name === "string" && typeof a.size === "number" && typeof a.browser_download_url === "string") {
      assets.push({ name: a.name, size: a.size, url: a.browser_download_url });
    }
  }
  return {
    tag: r.tag_name,
    published: typeof r.published_at === "string" ? r.published_at : "",
    page: typeof r.html_url === "string" ? r.html_url : RELEASES,
    assets,
  };
}


function classify(a: Asset): Installer | null {
  const n = a.name.toLowerCase();
  const arch: Arch | null = /aarch64|arm64/.test(n) ? "arm64" : /x64|x86_64|amd64/.test(n) ? "x64" : null;
  const hit = (os: Os, format: Format): Installer => ({ ...a, os, arch, format });
  if (n.endsWith(".dmg")) return hit("mac", "dmg");
  if (n.endsWith("-setup.exe")) return hit("win", "exe");
  if (n.endsWith(".msi")) return hit("win", "msi");
  if (n.endsWith(".deb")) return hit("linux", "deb");
  if (n.endsWith(".rpm")) return hit("linux", "rpm");
  if (n.endsWith(".appimage")) return hit("linux", "appimage");
  return null;
}

const OS_ORDER: Os[] = ["mac", "win", "linux"];
const FORMAT_ORDER: Format[] = ["dmg", "exe", "msi", "deb", "rpm", "appimage"];


export function installersOf(r: Release): Installer[] {
  return r.assets
    .map(classify)
    .filter((x): x is Installer => !!x)
    .sort(
      (a, b) =>
        OS_ORDER.indexOf(a.os) - OS_ORDER.indexOf(b.os) ||
        FORMAT_ORDER.indexOf(a.format) - FORMAT_ORDER.indexOf(b.format) ||
        (a.arch === "arm64" ? 0 : 1) - (b.arch === "arm64" ? 0 : 1),
    );
}


export async function fetchLatestRelease(init?: RequestInit): Promise<Release | null> {
  try {
    const res = await fetch(LATEST_API, { ...init, headers: { Accept: "application/vnd.github+json", ...init?.headers } });
    if (!res.ok) return null;
    const r = parseRelease(await res.json());
    return r && installersOf(r).length ? r : null;
  } catch {
    return null;
  }
}
