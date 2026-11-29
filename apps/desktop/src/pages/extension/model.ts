

import { FileVideoIcon, Image01Icon, MusicNote01Icon, PlayListIcon } from "@hugeicons/core-free-icons";
import { joinList, t } from "@/i18n";
import { newerVersion } from "@/lib/appUpdate";
import { whenLabel } from "@/lib/format";
import { getState } from "@/lib/store";
import type { Sniffed } from "@/lib/types";
import type { HugeIcon, Step } from "@/parts";





export type ExtSeen = { connected: boolean; lastSeen: number | null; version: string | null; browser: string | null };


export type BrowserStatus = { id: string; name: string; installed: boolean; registered: boolean; manifest: string; also?: string[] };


export type HostStatus = { ok: boolean; missing?: boolean; exe?: string; wrapper?: string; wrapperOk?: boolean; browsers?: BrowserStatus[] };


export type ExtStatus = ExtSeen & { host?: HostStatus };


export type ExtTest = { host: HostStatus; reply: { app: boolean; version?: string; clipboard?: boolean } | null; error: string | null; extension?: ExtSeen };



export type BrowserInfo = { id: string; name: string; page: string; help: boolean };



export const BROWSERS: BrowserInfo[] = [
  { id: "chrome", name: "Chrome", page: "chrome://extensions", help: true },
  { id: "edge", name: "Edge", page: "edge://extensions", help: true },
  { id: "brave", name: "Brave", page: "brave://extensions", help: true },
  { id: "arc", name: "Arc", page: "arc://extensions", help: true },
  { id: "vivaldi", name: "Vivaldi", page: "vivaldi://extensions", help: true },
  { id: "opera", name: "Opera", page: "opera://extensions", help: true },
  { id: "opera-gx", name: "Opera GX", page: "opera://extensions", help: true },
  { id: "aside", name: "Aside", page: "chrome://extensions", help: true },
  { id: "chromium", name: "Chromium", page: "chrome://extensions", help: true },
  { id: "chrome-beta", name: "Chrome Beta", page: "chrome://extensions", help: true },
  { id: "chrome-dev", name: "Chrome Dev", page: "chrome://extensions", help: true },
  { id: "chrome-canary", name: "Chrome Canary", page: "chrome://extensions", help: true },
  { id: "chrome-for-testing", name: "Chrome for Testing", page: "chrome://extensions", help: true },
  { id: "edge-beta", name: "Edge Beta", page: "edge://extensions", help: true },
  { id: "edge-dev", name: "Edge Dev", page: "edge://extensions", help: true },
  { id: "edge-canary", name: "Edge Canary", page: "edge://extensions", help: true },
];

export const browserOf = (id?: string | null): BrowserInfo => BROWSERS.find((b) => b.id === id) ?? { id: id ?? "chrome", name: id || "Chrome", page: "chrome://extensions", help: true };


export const seenBrowser = (b?: string | null) => (b ? browserOf(b).name : "");


export function browserOptions(host: HostStatus | null): { value: string; label: string; description?: string }[] {
  const inst = new Set((host?.browsers ?? []).filter((b) => b.installed).map((b) => b.id));
  const list = BROWSERS.slice().sort((a, b) => Number(inst.has(b.id)) - Number(inst.has(a.id)));
  return list.map((b) => ({ value: b.id, label: b.name, description: inst.has(b.id) ? t("Installed") : undefined }));
}






export function extLine(st: ExtStatus | null): { text: string; live: boolean } {
  if (!st) return { text: t("Checking for the extension…"), live: false };
  if (st.connected) return { text: st.browser ? t("Connected · {browser}", { browser: seenBrowser(st.browser) }) : t("Connected§legacy-55e00037"), live: true };
  if (st.lastSeen) return { text: t("Not connected · Last seen {when}", { when: whenLabel(st.lastSeen) }), live: false };
  return { text: t("Not connected yet"), live: false };
}


export function extCard(st: ExtStatus | null): { title: string; desc: string } {
  if (!st) return { title: t("Checking for the extension…"), desc: "" };
  if (st.connected) {

    const app = getState().appUpdate?.current;
    const old = !!(app && st.version && newerVersion(app, st.version));
    return {
      title: t("Extension connected"),
      desc: [
        seenBrowser(st.browser),
        st.version ? t("Version {version}", { version: st.version }) : "",
        old ? t("Older than NexusVL. Click “Reload” on the Extensions page") : t("Checked in {when}", { when: whenLabel(st.lastSeen) }),
      ]
        .filter(Boolean)
        .join(" · "),
    };
  }
  if (st.lastSeen) return { title: t("Extension not connected yet"), desc: t("Last seen {when}. The browser is closed or the extension is turned off", { when: whenLabel(st.lastSeen) }) };
  return { title: t("Extension not connected yet"), desc: t("Once the extension is installed and the browser is open, this changes to “Connected”") };
}



export function testSteps(test: ExtTest, st: ExtStatus | null): { steps: Step[]; fix: boolean } {
  const host = test.host ?? { ok: false };
  const ext = test.extension ?? st;
  const inst = (host.browsers ?? []).filter((b) => b.installed);
  const reg = (host.browsers ?? []).filter((b) => b.registered).map((b) => b.name);
  const miss = inst.filter((b) => !b.registered).map((b) => b.name);
  let first: Step;
  if (host.ok) first = { label: t("Browsers know how to find NexusVL"), sub: joinList(reg) || t("Browsers§legacy-ce51cf40"), s: "done", fresh: true };
  else if (host.missing) first = { label: t("Browsers don't know how to find NexusVL yet"), sub: t("Couldn't find the nexusvl program that comes with NexusVL. Try reinstalling NexusVL"), s: "err" };
  else if (host.wrapperOk === false) first = { label: t("Registered to a different copy of NexusVL"), sub: t("Click “Repair” to register again"), s: "err" };
  else if (reg.length && miss.length) first = { label: t("Some browsers aren't registered yet§legacy-da50f291"), sub: t("Not registered: {missing}. Already registered: {done}", { missing: joinList(miss), done: joinList(reg) }), s: "err" };
  else first = { label: t("Browsers don't know how to find NexusVL yet"), sub: t("Click “Repair” to register"), s: "err" };
  const second: Step = !host.ok
    ? { label: t("Reach NexusVL"), sub: t("Test again after registering"), s: "todo" }
    : test.reply?.app
      ? { label: t("The extension can reach NexusVL"), sub: test.reply.version ? t("NexusVL version {version}", { version: test.reply.version }) : undefined, s: "done", fresh: true }
      : { label: t("The extension can't reach NexusVL"), sub: test.error || t("The connector didn't respond"), s: "err" };
  const third: Step = ext?.connected
    ? { label: t("Extension online"), sub: t("Checked in {when}", { when: whenLabel(ext.lastSeen) }), s: "done", fresh: true }
    : { label: t("No check-in from the extension yet"), sub: t("Install the extension with the steps below. It connects within a minute while the browser is open"), s: "todo" };
  return { steps: [first, second, third], fix: !host.ok && !host.missing };
}


export function testToast(test: ExtTest): [string, string] {
  const on = !!test.extension?.connected;
  if (test.host?.ok && test.reply?.app) return on ? [t("All good"), t("The extension and NexusVL are connected")] : [t("NexusVL is ready"), t("Install the extension and open the browser. It connects within a minute")];
  if (on && !test.host?.missing) return [t("Some browsers aren't registered yet§legacy-9a312606"), t("Click “Repair” to register so the extension works in other browsers too")];
  return [t("Not connected yet"), t("See which step above didn't pass")];
}



export type Kind = "all" | "video" | "audio" | "image";


export const kindOf = (s: Sniffed): Exclude<Kind, "all"> => (s.i === "music" ? "audio" : s.i === "image" ? "image" : "video");

const SNIFF_ICON: Record<string, HugeIcon> = { list: PlayListIcon, film: FileVideoIcon, music: MusicNote01Icon, image: Image01Icon };
export const sniffIcon = (s: Sniffed): HugeIcon => SNIFF_ICON[s.i] ?? FileVideoIcon;
