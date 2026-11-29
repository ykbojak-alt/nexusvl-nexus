// 浏览器插件菜单「字幕」那一节交给 NexusVL 的字幕任务（core 的 subs 后台任务，按网址只下一条字幕）在下载列表里的一行。
// 和任务行同一套样子：网站图标、视频标题、「字幕 · SRT」，下面一块按状态：正在下（不知道进度的进度条）→ 好了（已完成 · 文件名 · 在访达中显示）/ 没下成（原因）。
// 进场、退场、其余行让位和任务行一样（配方 c1，ROW_SPRING / ROW_EXIT）。不能选中（没有详情），上下键跳过它。
// 任务只在这次打开 NexusVL 期间记着（core 的 tasks 最近 50 个），重开以后就没了；文件和素材库里的文字照样在。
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

/** 从列表里去掉（只是这边不显示了，文件不动） */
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
              {/* 任务自己说现在在做什么（core 的 subtitle::from_url：正在下载 / 正在翻译 / 正在保存，已经按界面语言写好）；
                  原来按进度猜（翻译时下好原文是 30），不翻译的任务快结束时也闪「正在翻译字幕…」 */}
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
