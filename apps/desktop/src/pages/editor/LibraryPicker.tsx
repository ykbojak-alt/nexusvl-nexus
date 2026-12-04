import { t } from "@/i18n";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@/lib/bridge";
import { Dialog } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { TextField } from "@/components/ui/text-field";
import { Icon, type HugeIcon } from "@/parts";
import { Film01Icon, Image02Icon, MusicNote01Icon } from "@hugeicons/core-free-icons";
import type { Asset, AssetKind, LibPage } from "@/pages/library/model";

// Only media the editor can use as a clip; the library keeps many kinds.
type PickKind = "video" | "audio" | "image";
const ALL_PICK_KINDS: PickKind[] = ["video", "audio", "image"];

function kindOf(a: Asset): PickKind | null {
  const k = a.type as AssetKind;
  return k === "video" || k === "audio" || k === "image" ? k : null;
}

function kindIcon(kind: PickKind): HugeIcon {
  if (kind === "audio") return MusicNote01Icon;
  if (kind === "image") return Image02Icon;
  return Film01Icon;
}

const PAGE_LIMIT = 200;

/**
 * Compact library picker for "Add clip": a dialog that queries the same
 * `library_query` the Library page uses, filtered to video/audio/image, with a
 * kind filter + title search. Picking an item hands back the Asset; the caller
 * imports its `path` via `recorder_project_media_import`. Only existing files
 * are offered (a moved file can't be imported).
 *
 * `kinds` narrows what the picker offers: "add a clip" takes all three, but the
 * empty-editor "start a project from a Library asset" path passes video/audio
 * only — `editor_project_from_asset` rejects images (F-2).
 */
export function LibraryPicker({
  open,
  busy,
  kinds = ALL_PICK_KINDS,
  onOpenChange,
  onPick,
}: {
  open: boolean;
  busy?: boolean;
  kinds?: PickKind[];
  onOpenChange: (open: boolean) => void;
  onPick: (a: Asset) => void;
}) {
  const [kind, setKind] = useState<PickKind | "">("");
  const [q, setQ] = useState("");
  const [items, setItems] = useState<Asset[]>([]);
  const [loading, setLoading] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const gen = useRef(0);

  const load = useCallback(async (kindArg: PickKind | "", text: string) => {
    const my = ++gen.current;
    setLoading(true);
    setErr(null);
    try {
      const query: Record<string, unknown> = { limit: PAGE_LIMIT, offset: 0 };
      if (kindArg) query.kind = kindArg;
      if (text.trim()) query.q = text.trim();
      const r = await invoke<LibPage>("library_query", { q: query });
      if (my !== gen.current) return;
      const allowed = new Set(kinds);
      setItems((r.items ?? []).filter((a) => a.exists && kindOf(a) !== null && allowed.has(kindOf(a)!)));
    } catch (e) {
      if (my === gen.current) setErr(String(e));
    } finally {
      if (my === gen.current) setLoading(false);
    }
  }, [kinds]);

  // Reload whenever the dialog opens or the filters change; debounce the search.
  useEffect(() => {
    if (!open) return;
    const id = window.setTimeout(() => void load(kind, q), 180);
    return () => window.clearTimeout(id);
  }, [open, kind, q, load]);

  const filters = useMemo(
    () => [
      { value: "" as const, label: t("All"), icon: null },
      ...kinds.map((k) => ({ value: k, label: t(k === "video" ? "Video" : k === "audio" ? "Audio" : "Image"), icon: kindIcon(k) })),
    ],
    [kinds],
  );

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("Add from Library")}
      description={t("Pick a video, audio or image to add at the playhead")}
      size="lg"
      closeLabel={t("Close")}
    >
      <div className="cp-libpick">
        <div className="cp-libpick-bar">
          <div className="cp-libpick-kinds" role="tablist" aria-label={t("Media type")}>
            {filters.map((f) => (
              <button
                key={f.value || "all"}
                type="button"
                role="tab"
                aria-selected={kind === f.value}
                className={`cp-libpick-kind${kind === f.value ? " is-active" : ""}`}
                onClick={() => setKind(f.value)}
              >
                {f.icon && <Icon icon={f.icon} size={15} />}
                {f.label}
              </button>
            ))}
          </div>
          <TextField
            size="sm"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={t("Search by title")}
            aria-label={t("Search by title")}
          />
        </div>

        {err ? (
          <div className="cp-libpick-empty">{t("Couldn't load the Library§legacy-fdc6609d")}</div>
        ) : loading && items.length === 0 ? (
          <div className="cp-libpick-empty">{t("Loading…")}</div>
        ) : items.length === 0 ? (
          <div className="cp-libpick-empty">{t("No matching media in the Library")}</div>
        ) : (
          <ul className="cp-libpick-list" role="listbox" aria-label={t("Library media")}>
            {items.map((a) => {
              const k = kindOf(a)!;
              return (
                <li key={a.id}>
                  <button
                    type="button"
                    role="option"
                    aria-selected="false"
                    className="cp-libpick-item"
                    disabled={busy}
                    onClick={() => onPick(a)}
                  >
                    <span className="cp-libpick-ic">
                      <Icon icon={kindIcon(k)} size={16} />
                    </span>
                    <span className="cp-libpick-main">
                      <span className="cp-libpick-title">{a.title || a.path}</span>
                      <span className="cp-libpick-meta">{[a.dur, a.size].filter(Boolean).join(" · ")}</span>
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </Dialog>
  );
}
