import { t } from "@/i18n";
import { useCallback, useEffect, useState } from "react";
import { invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { Button } from "@/components/ui/button";
import { Icon } from "@/parts";
import { Copy01Icon, Delete02Icon, LayoutIcon } from "@hugeicons/core-free-icons";

// W-073-P7c: Concat media-bin Templates tab (spec 08-media-bin.md §3) —
// "My Templates": save the current project timeline (layers doc + its
// media, hardlinked) and re-apply it to any project later.

type TemplateInfo = {
  id: string;
  name: string;
  createdMs: number;
  clipCount: number;
  mediaFiles: number;
};

type TemplateSaveResult = TemplateInfo & { linked: number; missing: number };
type TemplateApplyResult = {
  applied: boolean;
  clips: number;
  mediaLinked: number;
  mediaMissing: string[];
};

function shortDate(ms: number): string {
  if (!ms) return "";
  try {
    return new Date(ms).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
  } catch {
    return "";
  }
}

export function TemplatesPane({
  projectId,
  onApplied,
  onBeforeApply,
  busy,
}: {
  projectId?: string;
  /** Called after a template is applied — the Editor reloads the project. */
  onApplied?: () => void;
  /** Called right before the apply replaces the timeline (capture undo). */
  onBeforeApply?: () => void;
  busy?: boolean;
}) {
  const [items, setItems] = useState<TemplateInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [working, setWorking] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      const list = await invoke<TemplateInfo[]>("recorder_project_templates_list");
      setItems(Array.isArray(list) ? list : []);
      setErr(null);
    } catch (e) {
      setErr(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const saveCurrent = async () => {
    if (!projectId || working) return;
    const name = window.prompt(t("Template name"), t("My template"));
    if (name == null) return;
    setWorking(true);
    try {
      const r = await invoke<TemplateSaveResult>("recorder_project_template_save", {
        projectId,
        name: name.trim() || t("My template"),
      });
      notify(
        t("Template saved"),
        r.missing > 0
          ? t("{missing} media file(s) were missing", { missing: r.missing })
          : t("{clips} clip(s) · {files} media file(s)", {
              clips: r.clipCount,
              files: r.mediaFiles,
            }),
      );
      await reload();
    } catch (e) {
      notify(t("Couldn't save template"), String(e));
    } finally {
      setWorking(false);
    }
  };

  const apply = async (tpl: TemplateInfo) => {
    if (!projectId || working) return;
    // A template replaces the whole timeline — confirm before doing it.
    if (!window.confirm(t("Replace the current timeline with this template?"))) return;
    setWorking(true);
    try {
      // Snapshot the current timeline first so apply is a single undo step.
      onBeforeApply?.();
      const r = await invoke<TemplateApplyResult>("recorder_project_template_apply", {
        projectId,
        templateId: tpl.id,
      });
      if (r.mediaMissing.length > 0) {
        notify(
          t("Template applied with missing media"),
          t("{count} media file(s) could not be restored", { count: r.mediaMissing.length }),
        );
      } else {
        notify(t("Template applied"), t("{clips} clip(s) on the timeline", { clips: r.clips }));
      }
      onApplied?.();
      await reload();
    } catch (e) {
      notify(t("Couldn't apply template"), String(e));
    } finally {
      setWorking(false);
    }
  };

  const remove = async (tpl: TemplateInfo) => {
    if (working) return;
    setWorking(true);
    try {
      await invoke("recorder_project_template_delete", { templateId: tpl.id });
      await reload();
    } catch (e) {
      notify(t("Couldn't delete template"), String(e));
    } finally {
      setWorking(false);
    }
  };

  const disabled = busy || working || !projectId;

  return (
    <div className="cx-media-body">
      <div className="cx-media-main">
        <div className="cx-media-bar">
          <span className="cx-media-hint">{t("My Templates")}</span>
          <Button size="sm" onClick={() => void saveCurrent()} disabled={disabled}>
            {working ? t("Working…") : t("Save current as template")}
          </Button>
        </div>
        <div className="cx-media-grid" role="list">
          {err ? (
            <div className="cx-media-empty">{t("Couldn't load templates")}</div>
          ) : loading ? (
            <div className="cx-media-empty">{t("Loading…")}</div>
          ) : items.length === 0 ? (
            <div className="cx-media-empty">
              {t("No templates yet — save the current timeline to reuse its layout and media.")}
            </div>
          ) : (
            items.map((tpl) => (
              <div key={tpl.id} role="listitem" className="cx-mediacard cx-template-card">
                <span className="cx-mediacard-thumb">
                  <Icon icon={LayoutIcon} size={22} />
                </span>
                <span className="cx-mediacard-name">{tpl.name}</span>
                <span className="cx-mediacard-meta">
                  {[
                    shortDate(tpl.createdMs),
                    t("{clips} clips", { clips: tpl.clipCount }),
                    t("{files} files", { files: tpl.mediaFiles }),
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
                <span className="cx-template-actions">
                  <Button size="sm" variant="secondary" onClick={() => void apply(tpl)} disabled={disabled}>
                    <Icon icon={Copy01Icon} size={13} />
                    {t("Apply")}
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => void remove(tpl)} disabled={disabled}>
                    <Icon icon={Delete02Icon} size={13} />
                    {t("Delete")}
                  </Button>
                </span>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
