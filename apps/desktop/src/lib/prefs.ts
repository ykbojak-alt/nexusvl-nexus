

const PREFIX = "nexusvl3:";
const mem: Record<string, unknown> = {};


const FROM_V2: [string, string][] = [
  ["obSeen", "onboarded"],
  ["ob", "ob"],
  ["sideOff", "sideOff"],
];

function migrate() {
  try {
    if (localStorage.getItem(PREFIX + "migrated")) return;
    for (const [from, to] of FROM_V2) {
      const v = localStorage.getItem("nexusvl2:" + from);
      if (v != null && localStorage.getItem(PREFIX + to) == null) localStorage.setItem(PREFIX + to, v);
    }
    localStorage.setItem(PREFIX + "migrated", "1");
  } catch {

  }
}
migrate();

export function getPref<T>(k: string, d: T): T {
  try {
    const v = localStorage.getItem(PREFIX + k);
    return v == null ? d : (JSON.parse(v) as T);
  } catch {
    return k in mem ? (mem[k] as T) : d;
  }
}

export function setPref(k: string, v: unknown) {
  try {
    localStorage.setItem(PREFIX + k, JSON.stringify(v));
  } catch {
    mem[k] = v;
  }
}
