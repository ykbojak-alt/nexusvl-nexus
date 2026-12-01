


import { ArrowDown01Icon, ArrowUp01Icon, ClosedCaptionIcon, Delete02Icon, Edit02Icon, Exchange01Icon, FolderLibraryIcon, GitMergeIcon, Tag01Icon } from "@hugeicons/core-free-icons";
import { motion, useReducedMotion } from "motion/react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { AlertDialog, Dialog } from "@/components/ui/dialog";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { Popover } from "@/components/ui/popover";
import { TextField } from "@/components/ui/text-field";
import { Tooltip } from "@/components/ui/tooltip";
import { t, tx } from "@/i18n";
import { errText, fileSrc, invoke } from "@/lib/bridge";
import { clock } from "@/lib/format";
import { notify } from "@/lib/notify";
import { useApp } from "@/lib/store";
import { Icon, TipIcon } from "@/parts";
import { concat, convertMany, moveToTrash, tagMany, TRASH } from "./act";
import { setCategoryMany } from "./categories";
import { concatable, concatInfo, isRecording, needMp4, type Asset } from "./model";

export function BatchBar({ picked, tags, onClear, onDone }: { picked: Asset[]; tags: [string, number][]; onClear: () => void; onDone: () => void }) {
  const reduce = useReducedMotion();
  const cats = useApp((s) => s.categories);
  const [catOpen, setCatOpen] = useState(false);
  const [tagOpen, setTagOpen] = useState(false);
  const [del, setDel] = useState<"trash" | "remove" | null>(null);
  const vids = concatable(picked);
  const toMp4 = needMp4(picked);
  const n = picked.length;
  // W-REC-BATCH: recorder-only actions apply to the recording subset of the selection.
  const recs = picked.filter((a) => isRecording(a) && a.exists);

  const off = reduce ? { opacity: 0 } : { opacity: 0, transform: "translateY(20px)" };

  const startConvert = () => {
    const videos = picked.filter((a) => a.type === "video" && a.exists);

    const notes = [
      picked.length - videos.length ? t("{n} items aren't videos and were skipped", { n: picked.length - videos.length }) : "",
      videos.length - toMp4.length ? t("{n} are already MP4", { n: videos.length - toMp4.length }) : "",
    ]
      .filter(Boolean)
      .join(t(", §legacy-e795cdc2"));
    convertMany(toMp4, notes);
    onDone();
  };

  type BatchOut = { exported?: number; removed?: number; skipped?: number; errors?: { path: string; error: string }[] };

  const errNote = (errors?: { path: string; error: string }[]) => (errors?.length ? errors.slice(0, 3).map((x) => x.error).join("\n") : undefined);

  const runExport = async (cmd: "recorder_export_subtitled_many" | "recorder_export_annotated_many") => {
    const r = await invoke<BatchOut>(cmd, { paths: recs.map((a) => a.path) }).catch((e) => {
      notify(t("Export didn't finish"), errText(e));
      return null;
    });
    if (!r) return;
    notify(
      t("{ok} exported, {skipped} had nothing to burn, {bad} failed", { ok: r.exported ?? 0, skipped: r.skipped ?? 0, bad: r.errors?.length ?? 0 }),
      errNote(r.errors),
    );
  };

  const runDelete = async (trashFiles: boolean) => {
    setDel(null);
    const r = await invoke<BatchOut>("recorder_delete_many", { paths: recs.map((a) => a.path), trashFiles }).catch((e) => {
      notify(t("Couldn't remove the recordings"), errText(e));
      return null;
    });
    if (!r) return;
    notify(
      trashFiles ? t("{n} recordings moved to {trash}", { n: r.removed ?? 0, trash: t(TRASH) }) : t("{n} recordings removed", { n: r.removed ?? 0 }),
      errNote(r.errors),
    );
    onDone();
  };

  return (
    <>
      <motion.div
        className="lib-batch"
        role="toolbar"
        aria-label={t("Selection actions")}
        initial={off}
        animate={{ opacity: 1, transform: "translateY(0px)" }}
        exit={off}
        transition={{ type: "spring", duration: 0.3, bounce: 0 }}
      >
        <span className="n" aria-live="polite">
          {n ? tx("<b>{n}</b> selected", { n, b: (s) => <b className="num">{s}</b> }) : t("Click items to select them")}
        </span>
        <Tooltip content={toMp4.length ? t("{n} videos will be converted one at a time", { n: toMp4.length }) : t("The selected videos are already MP4")}>
          <Button size="sm" variant="ghost" icon={<Icon icon={Exchange01Icon} size={14} />} disabled={!toMp4.length} onClick={startConvert}>
            {t("Convert to MP4§legacy-792c7da3")}
          </Button>
        </Tooltip>
        <Tooltip content={vids.length < 2 ? t("Select two or more videos") : t("Combine into one video, in the order you selected them")}>
          <Button size="sm" variant="ghost" icon={<Icon icon={GitMergeIcon} size={14} />} disabled={vids.length < 2} onClick={() => setCatOpen(true)}>
            {t("Combine§legacy-630ca11b")}
          </Button>
        </Tooltip>
        <span className="lib-anchor">
          <Button size="sm" variant="ghost" icon={<Icon icon={Tag01Icon} size={14} />} disabled={!n} aria-haspopup="dialog" aria-expanded={tagOpen} onClick={() => setTagOpen((o) => !o)}>
            {t("Add tag")}
          </Button>
          <TagPopover open={tagOpen} n={n} tags={tags} onClose={() => setTagOpen(false)} onPick={(tag) => tagMany(picked, tag).then((ok) => ok && onDone())} />
        </span>
        {cats.length > 0 && (
          <DropdownMenu
            side="top"
            aria-label={t("Move to category")}
            items={[
              ...cats.map((c) => ({ label: c.name, description: t("{n} items§legacy-d2425bfe", { n: c.count }), onSelect: () => void setCategoryMany(picked.map((a) => a.id), c.id).then((ok) => ok && onDone()) })),
              { label: t("Uncategorized"), divider: true, onSelect: () => void setCategoryMany(picked.map((a) => a.id), null).then((ok) => ok && onDone()) },
            ]}
            trigger={({ triggerProps }) => (
              <Button size="sm" variant="ghost" icon={<Icon icon={FolderLibraryIcon} size={14} />} disabled={!n} {...triggerProps}>
                {t("Move to category")}
              </Button>
            )}
          />
        )}
        {recs.length > 0 && (
          <>
            <span className="sep" aria-hidden />
            <Tooltip content={t("Burn each recording's subtitles into a new MP4, added to the Library")}>
              <Button size="sm" variant="ghost" icon={<Icon icon={ClosedCaptionIcon} size={14} />} onClick={() => void runExport("recorder_export_subtitled_many")}>
                {t("Export subtitled")}
              </Button>
            </Tooltip>
            <Tooltip content={t("Burn each recording's annotations into a new MP4, added to the Library")}>
              <Button size="sm" variant="ghost" icon={<Icon icon={Edit02Icon} size={14} />} onClick={() => void runExport("recorder_export_annotated_many")}>
                {t("Burn annotations")}
              </Button>
            </Tooltip>
            <DropdownMenu
              side="top"
              aria-label={t("Delete recordings")}
              items={[
                { label: moveToTrash(), icon: Delete02Icon, danger: true, onSelect: () => setDel("trash") },
                { label: t("Remove from Library"), description: t("The files stay where they are"), onSelect: () => void runDelete(false) },
              ]}
              trigger={({ triggerProps }) => (
                <Button size="sm" variant="ghost" icon={<Icon icon={Delete02Icon} size={14} />} {...triggerProps}>
                  {t("Delete")}
                </Button>
              )}
            />
          </>
        )}
        <span className="sep" aria-hidden />
        <Button size="sm" variant="secondary" className="cp-pill" onClick={onClear}>
          {t("Done§legacy-c0b3fbff")}
        </Button>
      </motion.div>
      <ConcatDialog
        open={catOpen}
        initial={vids}
        skipped={picked.length - vids.length}
        onClose={() => setCatOpen(false)}
        onGo={(L) => {
          setCatOpen(false);
          concat(L);
          onDone();
        }}
      />
      <AlertDialog
        className="cp"
        open={del === "trash"}
        onOpenChange={(o) => !o && setDel(null)}
        title={t("Move {n} recordings to the {trash}?", { n: recs.length, trash: t(TRASH) })}
        confirmLabel={moveToTrash()}
        cancelLabel={t("Cancel")}
        danger
        onConfirm={() => void runDelete(true)}
      >
        <p className="cp-dlg-p">{t("The videos and their subtitle and annotation files move to the {trash} and leave the Library.", { trash: t(TRASH) })}</p>
      </AlertDialog>
    </>
  );
}


function TagPopover({ open, n, tags, onClose, onPick }: { open: boolean; n: number; tags: [string, number][]; onClose: () => void; onPick: (tag: string) => void }) {
  const [text, setText] = useState("");
  const go = (tag: string) => {
    if (!tag.trim()) return;
    onPick(tag.trim());
    setText("");
    onClose();
  };
  return (
    <Popover open={open} onClose={onClose} side="top" align="center" width={280} title={t("Tag {n} items", { n })} className="cp lib-tagpop">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          go(text);
        }}
      >
        <TextField size="sm" aria-label={t("Tag name")} placeholder={t("New tag, press Return to add")} value={text} maxLength={24} onChange={(e) => setText(e.target.value)} />
      </form>
      {tags.length > 0 && (
        <div className="lib-sugg" aria-label={t("Frequent tags")}>
          {tags.slice(0, 10).map(([tag]) => (
            <button key={tag} type="button" className="lib-chip" onClick={() => go(tag)}>
              {tag}
            </button>
          ))}
        </div>
      )}
    </Popover>
  );
}


function ConcatDialog({ open, initial, skipped, onClose, onGo }: { open: boolean; initial: Asset[]; skipped: number; onClose: () => void; onGo: (L: Asset[]) => void }) {
  const [list, setList] = useState<Asset[]>(initial);
  const [wasOpen, setWasOpen] = useState(open);

  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setList(initial);
  }
  const { total, sameRes } = concatInfo(list);
  const move = (k: number, d: number) =>
    setList((L) => {
      const j = k + d;
      if (j < 0 || j >= L.length) return L;
      const next = L.slice();
      [next[k], next[j]] = [next[j], next[k]];
      return next;
    });
  return (
    <Dialog
      className="cp"
      open={open}
      onOpenChange={(o) => !o && onClose()}
      title={t("Combine into one video")}
      description={t("Joined in the order below, {time} in total", { time: clock(total) })}
      closeLabel={t("Close")}
      footer={
        <>
          <Button variant="secondary" className="cp-pill" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button className="cp-pill" icon={<Icon icon={GitMergeIcon} size={14} />} onClick={() => onGo(list)}>
            {t("Combine§legacy-95071fbc")}
          </Button>
        </>
      }
    >
      <ol className="lib-cat">
        {list.map((a, k) => (

          <motion.li key={a.id} layout="position" transition={{ type: "spring", duration: 0.3, bounce: 0 }}>
            <span className="k num">{k + 1}</span>
            <span className="th">{a.thumb ? <img src={fileSrc(a.thumb)} alt="" /> : null}</span>
            <span className="t">{a.title}</span>
            <span className="d num">{a.dur}</span>
            <TipIcon size="sm" icon={ArrowUp01Icon} label={t("Move up§legacy-a73610f1")} disabled={k === 0} onClick={() => move(k, -1)} />
            <TipIcon size="sm" icon={ArrowDown01Icon} label={t("Move down§legacy-5a933927")} disabled={k === list.length - 1} onClick={() => move(k, 1)} />
          </motion.li>
        ))}
      </ol>
      <p className="cp-dnote lib-catnote">
        {sameRes ? t("The videos are the same size, so they're joined directly, which is fast. The original clips stay as they are.") : t("The videos are different sizes, so they're matched to the first one and re-encoded. This takes a bit longer.")}
        {                       }
        {skipped > 0 && " " + t("{n} selected items aren't videos or are missing, so they're left out.", { n: skipped })}
      </p>
    </Dialog>
  );
}
