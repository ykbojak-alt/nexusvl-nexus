// 「浏览器里发现的」：全局状态 sniffed（插件在网页里找到的视频、声音、图片、M3U8，最多 50 条；侧栏只放最近 3 条视频和声音，全部在这里）。
// 点「下载」交给 shell/actions.ts 的 downloadSniffed（带上来源页面和请求头，跳到下载页）。
// 动效：新发现的一条插在最上面，进场照下载列表（opacity + 上方 8px，弹簧 0.4s 不回弹，其余行让位，配方 c1）；
// 「不要了」退场 opacity + scale .95、150ms（c3）；换种类不播（功能性数据不重播）。
// 「插件能做什么」：静态说明。
import { ClipboardIcon, Copy01Icon, Delete02Icon, Download04Icon, Globe02Icon, Layers01Icon, LinkSquare02Icon, MoreHorizontalIcon, PlayListIcon, SearchList01Icon } from "@hugeicons/core-free-icons";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { memo, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { N_, t, type Key } from "@/i18n";
import { openUrl } from "@/lib/bridge";
import { whenLabel } from "@/lib/format";
import { useMinute } from "@/lib/hooks";
import { takeSniffed, useApp } from "@/lib/store";
import type { Sniffed } from "@/lib/types";
import { Icon, type HugeIcon } from "@/parts";
import { copyWithToast, downloadSniffed } from "@/shell/actions";
import { kindOf, sniffIcon, type Kind } from "./model";

const SPRING = { type: "spring", duration: 0.4, bounce: 0 } as const;
const EXIT = { duration: 0.15, ease: [0.23, 1, 0.32, 1] } as const;

export function Found() {
  const sniffed = useApp((s) => s.sniffed);
  const [kind, setKind] = useState<Kind>("all");
  const minute = useMinute(sniffed.length > 0);
  const counts = useMemo(() => {
    const c = { video: 0, audio: 0, image: 0 };
    for (const s of sniffed) c[kindOf(s)]++;
    return c;
  }, [sniffed]);
  const list = kind === "all" ? sniffed : sniffed.filter((s) => kindOf(s) === kind);

  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("Found in browser")}</h2>
        <p>{t("What the extension finds while you watch videos in your browser. Click “Download” to send it to NexusVL")}</p>
        {sniffed.length > 0 && (
          <span className="end">
            <SegmentedControl
              aria-label={t("Type")}
              size="sm"
              value={kind}
              onChange={(v) => setKind(v as Kind)}
              options={[
                { value: "all", label: t("All"), count: sniffed.length },
                { value: "video", label: t("Video§legacy-c20f7618"), count: counts.video || undefined, disabled: !counts.video },
                { value: "audio", label: t("Audio§legacy-47340081"), count: counts.audio || undefined, disabled: !counts.audio },
                { value: "image", label: t("Image§legacy-d24c10d3"), count: counts.image || undefined, disabled: !counts.image },
              ]}
            />
          </span>
        )}
      </div>
      {list.length ? (
        <ul className="cp-pane cp-found" aria-label={t("Found in browser")}>
          <AnimatePresence key={kind} mode="popLayout" initial={false}>
            {list.map((s) => (
              <FoundRow key={s.url} s={s} minute={minute} layoutOn={list.length <= 40} />
            ))}
          </AnimatePresence>
        </ul>
      ) : (
        <div className="cp-pane cp-pane-empty">
          <EmptyState bare icon={SearchList01Icon} title={t("Nothing to download yet")} text={t("Videos, audio and images the extension finds while you watch videos in your browser show up here, ready to download in one click")} />
        </div>
      )}
    </section>
  );
}

/** minute：每分钟变一次，让「5 分钟前」跟着走；layoutOn：行太多时关掉让位动画（布局动画在主线程，配方 c） */
const FoundRow = memo(function FoundRow({ s, layoutOn }: { s: Sniffed; minute: number; layoutOn: boolean }) {
  const reduce = useReducedMotion();
  const page = /^https?:\/\//.test(s.page_url) ? s.page_url : "";
  return (
    <motion.li
      layout={layoutOn ? "position" : false}
      className="cp-found-row"
      initial={{ opacity: 0, y: reduce ? 0 : -8 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, scale: reduce ? 1 : 0.95, transition: EXIT }}
      transition={SPRING}
    >
      <span className="ico" aria-hidden>
        <Icon icon={sniffIcon(s)} size={15} />
      </span>
      <div className="main">
        <div className="t" title={s.url}>
          {s.t}
        </div>
        <div className="s" title={s.page_title ? t("From “{title}”", { title: s.page_title }) : undefined}>
          {[s.m, s.host, whenLabel(s.at)].filter(Boolean).join(" · ")}
          {s.page_title ? " · " + t("From “{title}”", { title: s.page_title }) : ""}
        </div>
      </div>
      <div className="acts">
        <Button size="sm" variant="secondary" className="cp-pill" icon={<Icon icon={Download04Icon} size={14} />} onClick={() => downloadSniffed(s.url)}>
          {t("Download")}
        </Button>
        <DropdownMenu
          align="end"
          aria-label={t("More actions for “{title}”", { title: s.t })}
          items={[
            { label: t("Copy link"), icon: Copy01Icon, onSelect: () => copyWithToast(s.url, t("Link copied")) },
            ...(page ? [{ label: t("Open source page"), icon: Globe02Icon, onSelect: () => openUrl(page).catch(() => undefined) }] : []),
            { label: t("Dismiss"), icon: Delete02Icon, divider: true, onSelect: () => takeSniffed(s.url) },
          ]}
          trigger={({ triggerProps }) => <IconButton icon={MoreHorizontalIcon} label={t("More")} size="sm" title="" {...triggerProps} />}
        />
      </div>
    </motion.li>
  );
});

/* ---------------- 插件能做什么 ---------------- */

const FEATS: [HugeIcon, Key, Key][] = [
  [Download04Icon, N_("Two extra buttons on videos"), N_("“Download” saves it at the quality you choose. “Send to AI” prepares a transcript and key frames")],
  [PlayListIcon, N_("The toolbar lists what you can download on the page"), N_("Videos, audio, images and streaming video on the page (M3U8)")],
  [ClipboardIcon, N_("Asks when you copy a video link"), N_("Whether to download it with NexusVL, and tells you if you already have")],
  [LinkSquare02Icon, N_("Right-click menu"), N_("Right-click a link, video or image and choose “Download with NexusVL”")],
  [Layers01Icon, N_("Everything found shows up in NexusVL"), N_("In “Found in browser” on the left and on this page, ready to download in one click")],
];

export function Features() {
  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("What the extension does")}</h2>
      </div>
      <ul className="cp-pane cp-group cp-feats">
        {FEATS.map(([icon, title, desc]) => (
          <li key={title}>
            <Icon icon={icon} size={16} />
            <div>
              <b>{t(title)}</b>
              <small>{t(desc)}</small>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
