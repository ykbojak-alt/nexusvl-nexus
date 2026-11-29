// 下载页的操作：任务行的「更多」菜单、失败时的主按钮、移除。行和右侧详情共用，行为一致。
import { Album02Icon, ArrowDown01Icon, ArrowUp01Icon, Cancel01Icon, Copy01Icon, Delete02Icon, Folder01Icon, Globe02Icon, PlayIcon, RepeatIcon, StopIcon } from "@hugeicons/core-free-icons";
import type { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { t } from "@/i18n";
import { errText, invoke, openUrl, reveal } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { REVEAL } from "@/lib/os";
import { go } from "@/lib/route";
import { addJob, jobAction } from "@/lib/store";
import type { Job } from "@/lib/types";
import { copyWithToast, openDialog, openLogin } from "@/shell/actions";
import { errorText, recBusy, recording, type FailAction, type View } from "./model";

/** 用户点过「重试」的任务：再失败时状态块抖一次（配方 b3） */
export const retried = new Set<number>();

export function retry(j: Job) {
  retried.add(j.id);
  jobAction(j.id, "retry");
}

export function revealJob(j: Job) {
  reveal(j.path).catch((e) => notify(t("Couldn't open the folder"), errText(e)));
}

/** 录直播「停止并保存」：录制的进程收尾，录到的部分整理好放进素材库（后端 JobAction::Stop）。
 *  store.ts 的 jobAction 类型里没有 stop，这里直接调 job_action */
export function stopRecording(j: Job) {
  invoke<void>("job_action", { id: j.id, action: "stop" }).catch((e) => notify(t("Couldn't stop"), errText(e)));
}

/** title 不给时是「已移除」（按当前语言，调用时才翻译） */
export function removeJob(j: Job, title?: string, desc?: string) {
  jobAction(j.id, "remove").then((ok) => ok && notify(title ?? t("Removed"), desc ?? j.title));
}

/** 失败时的主按钮做的事（按钮文字见 model.failInfo） */
export function runFail(j: Job, a: FailAction) {
  switch (a) {
    case "login":
    case "verify":
      openLogin(j, a);
      break;
    case "retry":
      retry(j);
      break;
    case "open_page":
      openUrl(j.url).catch((e) => notify(t("Couldn't open the page§legacy-dbd70e33"), errText(e)));
      break;
    case "record_live":
      addJob({ url: j.url, record_live: true, origin: "ui" })
        .then(() => jobAction(j.id, "remove"))
        .catch((e) => notify(t("Couldn't start recording"), errText(e)));
      break;
    case "change_dir":
      invoke<string | null>("choose_save_dir")
        .then((d) => d && retry(j))
        .catch((e) => notify(t("Save location not changed"), errText(e)));
      break;
    case "settings":
      openDialog("settings");
      break;
  }
}

/** 任务行右边「更多」菜单的内容 */
export function rowMenu(j: Job, view: View, askCancel: (j: Job) => void): DropdownMenuItem[] {
  const copyLink: DropdownMenuItem = { label: t("Copy link"), icon: Copy01Icon, onSelect: () => copyWithToast(j.url, t("Link copied")) };
  const openPage: DropdownMenuItem = { label: t("Open in browser§legacy-cba2f6a7"), icon: Globe02Icon, onSelect: () => openUrl(j.url).catch(() => undefined) };
  if (j.state === "done")
    return [
      { label: t(REVEAL), icon: Folder01Icon, onSelect: () => revealJob(j) },
      ...(j.assetId != null ? [{ label: t("View in Library§legacy-8383fb66"), icon: Album02Icon, onSelect: () => go("library", { asset: j.assetId! }) }] : []),
      { ...copyLink, divider: true },
      openPage,
      { label: t("Remove from list§legacy-0fa73ee6"), icon: Delete02Icon, divider: true, onSelect: () => removeJob(j, t("Removed from list"), t("The file and its Library item are still there")) },
    ];
  if (j.state === "failed")
    return [
      { label: t("Retry"), icon: RepeatIcon, onSelect: () => retry(j) },
      { label: t("Copy error details"), icon: Copy01Icon, onSelect: () => copyWithToast(errorText(j), t("Error details copied"), t("Send it to us if you run into a problem")) },
      { ...copyLink, divider: true },
      openPage,
      { label: t("Remove§legacy-6135d415"), icon: Delete02Icon, danger: true, divider: true, onSelect: () => removeJob(j) },
    ];
  if (view === "choose") return [copyLink, openPage, { label: t("Remove§legacy-6135d415"), icon: Delete02Icon, danger: true, divider: true, onSelect: () => removeJob(j) }];
  // 录直播：不排先后、不暂停；「取消录制」会删掉录到的（先确认）
  if (recBusy(j))
    return [
      ...(recording(j) ? [{ label: t("Stop and save"), icon: StopIcon, onSelect: () => stopRecording(j) }] : []),
      { ...copyLink, divider: recording(j) },
      openPage,
      { label: t("Cancel recording"), icon: Cancel01Icon, danger: true, divider: true, onSelect: () => askCancel(j) },
    ];
  return [
    ...(j.state === "queue" && !j.boost ? [{ label: t("Start now"), icon: PlayIcon, onSelect: () => jobAction(j.id, "now") }] : []),
    { label: t("Move up§legacy-4c59efe7"), icon: ArrowUp01Icon, onSelect: () => jobAction(j.id, "up") },
    { label: t("Move down§legacy-2be7ee66"), icon: ArrowDown01Icon, onSelect: () => jobAction(j.id, "down") },
    { ...copyLink, divider: true },
    openPage,
    { label: t("Cancel download"), icon: Cancel01Icon, danger: true, divider: true, onSelect: () => askCancel(j) },
  ];
}
