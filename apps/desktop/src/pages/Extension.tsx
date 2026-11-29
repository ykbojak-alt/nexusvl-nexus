



import "./agent/agent.css";
import "./extension/extension.css";
import { t } from "@/i18n";
import { Topbar } from "@/shell/Topbar";
import { useExtPath, useExtStatus } from "./extension/act";
import { Features, Found } from "./extension/Found";
import { Install } from "./extension/Install";
import { extLine } from "./extension/model";
import { Browsers, StatusCard } from "./extension/Status";

export function Extension() {
  const [st, reload, setSt] = useExtStatus();
  const path = useExtPath();
  const line = extLine(st);
  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar
          title={t("Browser extension")}
          sub={
            <span className="cp-page-status">
              <span className="cp-live" data-off={!line.live || undefined} />
              {line.text}
            </span>
          }
        />
        <div className="cp-page-in">
          <div className="cp-page-grid">
            <div className="cp-page-main">
              <StatusCard st={st} setSt={setSt} reload={reload} />
              <Install st={st} path={path} />
              <Found />
            </div>
            <div className="cp-page-side">
              <Browsers st={st} reload={reload} />
              <Features />
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}
