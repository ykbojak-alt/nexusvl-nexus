



import "./agent/agent.css";
import { useEffect, useRef } from "react";
import { t } from "@/i18n";
import { clearParams, useRoute } from "@/lib/route";
import { useApp } from "@/lib/store";
import { Topbar } from "@/shell/Topbar";
import { useAgentInfo, useClients } from "./agent/act";
import { Calls } from "./agent/Calls";
import { Access, Connect } from "./agent/Connect";
import { clientName, mcpLine } from "./agent/model";
import { Presets } from "./agent/Presets";
import { Advanced, Tools } from "./agent/Tools";

export function Agent() {
  const on = useApp((s) => s.settings?.mcpOn ?? true);
  const clients = useClients();
  const info = useAgentInfo();
  const route = useRoute();
  const presetsRef = useRef<HTMLElement>(null);
  const line = mcpLine(on, clients);


  const mountedAt = useRef(Date.now());
  useEffect(() => {
    if (route.page !== "agent" || route.params.get("tab") !== "presets") return;
    const smooth = Date.now() - mountedAt.current > 400 && !matchMedia("(prefers-reduced-motion: reduce)").matches;
    requestAnimationFrame(() => presetsRef.current?.scrollIntoView({ block: "start", behavior: smooth ? "smooth" : "auto" }));
    clearParams();
  }, [route]);

  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar
          title={t("AI assistant")}
          sub={
            <span
              className="cp-page-status"
              title={(clients ?? []).map((c) => (c.connected ? t("{name}: connected", { name: clientName(c.name) }) : t("{name}: not connected", { name: clientName(c.name) }))).join("\n") || undefined}
            >
              <span className="cp-live" data-off={!line.live || undefined} />
              {line.text}
            </span>
          }
        />
        <div className="cp-page-in">
          <div className="cp-page-grid">
            <div className="cp-page-main">
              <Access on={on} clients={clients} />
              <Connect info={info} />
              <Calls info={info} />
              <Tools />
            </div>
            <div className="cp-page-side">
              <Advanced />
              <Presets ref={presetsRef} info={info} />
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}
