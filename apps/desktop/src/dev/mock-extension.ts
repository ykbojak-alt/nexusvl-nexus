

//








import type { MockHandler } from "./mock";

const qs = new URLSearchParams(location.search);
const MODE = qs.get("mock") === "empty" ? "off" : qs.get("ext");
const FROM = qs.get("extfrom") || "chrome";
const T0 = Date.now();
const HOME = "/Users/demo";
const DATA = `${HOME}/Library/Application Support/app.NexusVL.NexusVL`;
const EXT = "/Applications/NexusVL.app/Contents/Resources/extension";
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));


const ALL: [string, string, string, string[]?][] = [
  ["chrome", "Chrome", "Google/Chrome"],
  ["chrome-beta", "Chrome Beta", "Google/Chrome Beta"],
  ["chrome-dev", "Chrome Dev", "Google/Chrome Dev"],
  ["chrome-canary", "Chrome Canary", "Google/Chrome Canary"],
  ["chrome-for-testing", "Chrome for Testing", "Google/Chrome for Testing", ["Chromium"]],
  ["chromium", "Chromium", "Chromium"],
  ["edge", "Edge", "Microsoft Edge"],
  ["edge-beta", "Edge Beta", "Microsoft Edge Beta"],
  ["edge-dev", "Edge Dev", "Microsoft Edge Dev"],
  ["edge-canary", "Edge Canary", "Microsoft Edge Canary"],
  ["brave", "Brave", "BraveSoftware/Brave-Browser"],
  ["vivaldi", "Vivaldi", "Vivaldi"],
  ["opera", "Opera", "com.operasoftware.Opera", ["Google/Chrome"]],
  ["opera-gx", "Opera GX", "com.operasoftware.OperaGX", ["Google/Chrome"]],
  ["arc", "Arc", "Arc/User Data"],
  ["aside", "Aside", "Aside"],
];
const INSTALLED = new Set(["chrome", "arc", "aside"]);
const registered = new Set(MODE === "fix" ? ["chrome", "arc"] : ["chrome", "arc", "aside"]);

const nmh = (root: string) => `${HOME}/Library/Application Support/${root}/NativeMessagingHosts/app.nexusvl.bridge.json`;

function host() {
  if (MODE === "nohost" || MODE === "nohost-on") return { ok: false, missing: true };
  const browsers = ALL.map(([id, name, root, also]) => ({
    id,
    name,
    installed: INSTALLED.has(id),
    registered: registered.has(id),
    manifest: nmh(root),
    ...(also ? { also: also.map(nmh) } : {}),
  }));
  return {
    exe: "/Applications/NexusVL.app/Contents/MacOS/nexusvl",
    wrapper: `${DATA}/nexusvl-native-host`,
    wrapperOk: true,
    browsers,
    ok: browsers.filter((b) => b.installed).every((b) => b.registered),
  };
}

function seen() {
  if (MODE === "off" || MODE === "nohost") return { connected: false, lastSeen: null, version: null, browser: null };
  if (MODE === "gone") return { connected: false, lastSeen: T0 - 3 * 3600_000, version: "0.4.0", browser: FROM };
  return { connected: true, lastSeen: Date.now() - 20_000, version: "0.4.0", browser: FROM };
}

export const extensionHandlers: Record<string, MockHandler> = {
  extension_status: () => ({ ...seen(), host: host() }),
  extension_register: async () => {
    if (MODE === "nohost") throw new Error("Couldn't find the nexusvl command-line tool");
    await sleep(300);
    for (const id of INSTALLED) registered.add(id);
    return host();
  },
  extension_test: async (_a, ctx) => {
    await sleep(ctx.still ? 0 : 900);
    const h = host();
    if (!h.ok) return { host: h, reply: null, error: "The connector isn't registered yet", extension: seen() };
    return { host: h, reply: { app: true, version: "0.9.0", clipboard: true }, error: null, extension: seen() };
  },
  extension_path: () => EXT,
  extension_install_help: ({ browser }) => {
    const b = browser || "chrome";
    if (!INSTALLED.has(b)) throw new Error(`Couldn't find ${b === "edge" ? "Microsoft Edge" : b === "brave" ? "Brave Browser" : b === "arc" ? "Arc" : "Google Chrome"}. Install it first or choose another browser in Settings.`);
    return EXT;
  },
};
