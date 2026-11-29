



import { CircleArrowUp01Icon } from "@hugeicons/core-free-icons";
import { useEffect } from "react";
import { AlertDialog } from "@/components/ui/dialog";
import { t } from "@/i18n";
import { announceUpdated, downloadUpdate, interrupted, onUpdateStatus, requestRestart, restartNow, setRestartAsk, useRestartAsk } from "@/lib/appUpdate";
import { useApp } from "@/lib/store";
import { Collapse, Icon } from "@/parts";


export function UpdateRow() {
  const st = useApp((s) => s.appUpdate);
  const ready = st?.state === "ready";
  const show = !!st && !st.blocked && !!st.latest && (ready || st.state === "available");
  return (
    <Collapse open={show}>
      <div className="cp-side-update">
        <button className="cp-side-row" onClick={() => (ready ? requestRestart() : void downloadUpdate())}>
          <span className="glyph">
            <Icon icon={CircleArrowUp01Icon} size={15} />
          </span>
          <span className="t">{ready ? t("Update to {version}", { version: st?.latest ?? "" }) : t("Version {version} is available", { version: st?.latest ?? "" })}</span>
          <span className="trail">{ready ? t("Relaunch") : t("Update")}</span>
        </button>
      </div>
    </Collapse>
  );
}


export function AppUpdateHost() {
  const st = useApp((s) => s.appUpdate);
  const jobs = useApp((s) => s.jobs);
  const open = useRestartAsk();
  useEffect(() => {
    if (!st) return;
    announceUpdated(st);
    onUpdateStatus(st);
  }, [st]);
  const { downloads, recordings } = interrupted(jobs);
  return (
    <AlertDialog
      className="cp"
      open={open}
      onOpenChange={(o) => !o && setRestartAsk(false)}
      title={t("Relaunch NexusVL to update?")}
      confirmLabel={t("Relaunch")}
      cancelLabel={t("Later")}
      onConfirm={() => restartNow()}
    >
      {downloads > 0 && <p className="cp-dlg-p">{t("{n} downloads are in progress. They continue after NexusVL relaunches.", { n: downloads })}</p>}
      {recordings > 0 && <p className="cp-dlg-p">{t("{n} live stream recordings will stop. What's recorded so far is saved after NexusVL relaunches.", { n: recordings })}</p>}
    </AlertDialog>
  );
}
