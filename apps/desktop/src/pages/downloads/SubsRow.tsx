



import { AlertCircleIcon, Cancel01Icon, Copy01Icon, Delete02Icon } from "@hugeicons/core-free-icons";
import { motion, useReducedMotion } from "motion/react";
import { memo } from "react";
import { ShimmerText } from "@/components/ui/shimmer-loader";
import { t, tAny } from "@/i18n";
import { errText, invoke, reveal } from "@/lib/bridge";
import { siteLabel } from "@/lib/detect";
import { notify } from "@/lib/notify";
import { REVEAL } from "@/lib/os";
import { setState } from "@/lib/store";
import type { TaskStatus } from "@/lib/types";
import { Icon, ProgressBar, SiteIcon, Thumb, TipIcon } from "@/parts";
import { copyWithToast } from "@/shell/actions";
import { ROW_EXIT, ROW_SPRING } from "./JobRow";

type SubsResult = { path?: string; file?: string; lang?: string; cues?: number; assetId?: number | null };


const dismiss = (id: number) =>
  setState((s) => {
    const rest = { ...s.tasks };
    delete rest[id];
    return { tasks: rest };
  });

export const SubsRow = memo(function SubsRow({ task: x, layoutOn }: { task: TaskStatus; layoutOn: boolean }) {
  const reduce = useReducedMotion();
  const src = x.src ?? "";
  const site = src ? tAny(siteLabel(null, src)) : "";
  const r = (x.result ?? {}) as SubsResult;
  return (
    <motion.li
      layout={layoutOn ? "position" : false}
      className="cp-job"
      role="option"
      aria-selected={false}
      tabIndex={-1}
      data-task={x.id}
      initial={{ opacity: 0, y: reduce ? 0 : -8 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, scale: reduce ? 1 : 0.95, transition: ROW_EXIT }}
      transition={ROW_SPRING}
    >
      <Thumb site={src || null} />
      <div className="cp-job-body">
        <div className="cp-job-title" title={x.title}>
          {x.title}
        </div>
        <div className="cp-meta">
          {src && (
            <>
              <SiteIcon site={src} />
              <span>{site}</span>
              <span>·</span>
            </>
          )}
          <span>{t("Subtitles · SRT")}</span>
          {r.lang && (
            <>
              <span>·</span>
              <span className="mono">{r.lang}</span>
            </>
          )}
        </div>
        {x.st === "run" ? (
          <div className="cp-block">
            <div className="cp-line">
              {
                                                              }
              <ShimmerText className="cp-wait">{x.note || t("Downloading subtitles…")}</ShimmerText>
            </div>
            <div className="cp-gap">
              <ProgressBar p={0} indeterminate label={t("Downloading subtitles")} />
            </div>
          </div>
        ) : x.st === "ok" ? (
          <div className="cp-block cp-stats">
            <span className="ok">{t("Completed")}</span>
            {r.file && <span className="u">{r.file}</span>}
            {r.assetId != null && <span>{t("Text added to the library")}</span>}
            <button className="cp-link" onClick={() => reveal(r.path).catch((e) => notify(t("Couldn't open it"), errText(e)))}>
              {t(REVEAL)}
            </button>
          </div>
        ) : (
          <div className="cp-block cp-note" data-tone="err">
            <Icon icon={AlertCircleIcon} size={16} />
            <div className="grow">{x.err || t("Couldn't download the subtitles")}</div>
            <TipIcon size="sm" icon={Copy01Icon} label={t("Copy error details")} onClick={() => copyWithToast(x.err ?? "", t("Error details copied"), t("Send it to us if you run into a problem"))} />
          </div>
        )}
      </div>
      <div className="cp-job-actions">
        {x.st === "run" ? (
          <TipIcon size="sm" icon={Cancel01Icon} label={t("Cancel")} onClick={() => invoke<boolean>("task_cancel", { id: x.id }).catch(() => {})} />
        ) : (
          <TipIcon size="sm" icon={Delete02Icon} label={t("Remove from list§legacy-1b2fc557")} onClick={() => dismiss(x.id)} />
        )}
      </div>
    </motion.li>
  );
});
