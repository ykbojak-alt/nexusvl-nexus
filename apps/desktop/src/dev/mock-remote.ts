
//







import type { RemotePairing, RemoteStatus } from "@/lib/types";
import type { MockHandler } from "./mock";

const qs = new URLSearchParams(location.search);
const MODE = qs.get("mock") === "empty" ? "off" : qs.get("phone");
const STILL = qs.has("still");
const T0 = Date.now();
const MIN = 60_000;

const st: RemoteStatus = {
  enabled: MODE !== "off" && MODE !== "err",
  running: MODE !== "off" && MODE !== "err",
  port: 47863,
  hosts: ["192.168.1.23"],
  name: "Sol's MacBook Pro",
  error: MODE === "err" ? "Port 47863 is in use by another app, and no available port was found" : undefined,
  devices:
    MODE === "none" || MODE === "off"
      ? []
      : [
          { id: "k2Qx9a", name: "iPhone", platform: "ios", pairedAt: T0 - 3 * 86_400_000, lastSeen: T0 - 8_000, online: true },
          { id: "pX7m1c", name: "Pixel 9", platform: "android", pairedAt: T0 - 9 * 86_400_000, lastSeen: T0 - 26 * 60 * MIN, online: false },
        ],
};


function newPairing(): RemotePairing {
  const code = STILL ? "482913" : String(Math.floor(Math.random() * 1e6)).padStart(6, "0");
  const c = STILL ? "u7LxQ2cW9pVb3nRt0kYs4A" : Math.random().toString(36).slice(2, 24);
  return {
    uri: `nexusvl://pair?h=192.168.1.23&p=47863&fp=8f3kT1q0VbX2cYw9Lr7uNs4Ea6Hj5Gm1PdZoKiRtQe8&c=${c}&n=${encodeURIComponent(st.name)}`,
    code,

    expiresAt: STILL ? T0 + 272_000 : Date.now() + 5 * MIN,
    void: MODE === "void",
    left: MODE === "void" ? 0 : 5,
  };
}
let pairing: RemotePairing | null = null;

const copy = (): RemoteStatus => ({ ...st, devices: st.devices.map((d) => ({ ...d })) });

export const remoteHandlers: Record<string, MockHandler> = {
  remote_status: () => copy(),
  remote_enable: ({ on }, { emit }) => {
    st.enabled = st.running = !!on;
    st.error = undefined;
    if (!on) pairing = null;
    emit({ type: "remote" });
    return copy();
  },
  remote_pairing: ({ refresh }) => {
    if (!st.running) throw new Error("Turn on “Let phones connect to this computer” first");

    if (!pairing) pairing = newPairing();
    else if (refresh || pairing.expiresAt <= Date.now()) pairing = { ...newPairing(), void: false, left: 5 };
    return { ...pairing };
  },
  remote_revoke: ({ id }) => {
    const n = st.devices.length;
    st.devices = st.devices.filter((d) => d.id !== id);
    if (st.devices.length === n) throw new Error("Phone not found");
    return copy();
  },
};
