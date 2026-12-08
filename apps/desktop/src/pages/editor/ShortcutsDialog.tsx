import { t, type Key } from "@/i18n";
import { useEffect, useMemo, useState } from "react";
import { Dialog } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import {
  KEY_BINDINGS,
  chordFor,
  displayChord,
  getKeyOverrides,
  loadKeyOverrides,
  normalizeChord,
  resolveChord,
  saveKeyOverrides,
  setKeyOverrides,
  type EditorAction,
} from "./keymap";

// W-073 P7: rebindable editor shortcuts (Concat Settings›Shortcuts).
// Overrides persist in localStorage (keymap.ts); aliases always stay live.

const MAC = typeof navigator !== "undefined" && /mac/i.test(navigator.platform);

/** One row per action: label + every chord bound to it (lead + aliases). */
function actionRows() {
  const seen = new Map<EditorAction, { label: string; stub: boolean }>();
  for (const b of KEY_BINDINGS) {
    if (!seen.has(b.action)) seen.set(b.action, { label: b.label, stub: !!b.stub });
  }
  return [...seen.entries()].map(([action, meta]) => ({ action, ...meta }));
}

export function ShortcutsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [, force] = useState(0);
  const [capturing, setCapturing] = useState<EditorAction | null>(null);
  const [conflict, setConflict] = useState<string | null>(null);
  const rows = useMemo(actionRows, []);

  // Load persisted overrides when the dialog opens.
  useEffect(() => {
    if (open) {
      setKeyOverrides(loadKeyOverrides());
      force((n) => n + 1);
    }
  }, [open]);

  // Capture the next key while a row is in "press keys" mode.
  useEffect(() => {
    if (!capturing) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setCapturing(null);
        setConflict(null);
        return;
      }
      const chord = normalizeChord(e);
      // Ignore bare modifier presses.
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
      const other = resolveChord(chord);
      if (other && other !== capturing) {
        setConflict(t("Already used by {action}", { action: t(otherLabel(other) as Key) }));
        return;
      }
      const next = { ...getKeyOverrides(), [capturing]: chord };
      saveKeyOverrides(next);
      setCapturing(null);
      setConflict(null);
      force((n) => n + 1);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [capturing]);

  const unbind = (action: EditorAction) => {
    saveKeyOverrides({ ...getKeyOverrides(), [action]: null });
    force((n) => n + 1);
  };

  const resetAll = () => {
    saveKeyOverrides({});
    setConflict(null);
    force((n) => n + 1);
  };

  const resetOne = (action: EditorAction) => {
    const next = { ...getKeyOverrides() };
    delete next[action];
    saveKeyOverrides(next);
    force((n) => n + 1);
  };

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("Keyboard shortcuts")}
      description={t("Click a shortcut to rebind it. Changes apply immediately.")}
      closeLabel={t("Close")}
      size="lg"
    >
      <div className="cp-shortcuts">
        <div className="cp-shortcuts-head">
          <span className="cp-note">{conflict ?? ""}</span>
          <Button variant="secondary" onClick={resetAll}>{t("Reset all")}</Button>
        </div>
        <table className="cp-cheatsheet">
          <tbody>
            {rows.map(({ action, label, stub }) => {
              const lead = chordFor(action);
              const aliases = KEY_BINDINGS.filter((b) => b.action === action && b.alias).map((b) => b.alias!);
              const overridden = Object.prototype.hasOwnProperty.call(getKeyOverrides(), action);
              return (
                <tr key={action} className={capturing === action ? "cp-shortcut-capturing" : undefined}>
                  <td className="cp-cheatsheet-label">
                    {t(label as Key)}
                    {stub && <span className="cp-shortcut-stub"> {t("(planned)")}</span>}
                  </td>
                  <td className="cp-cheatsheet-keys">
                    {capturing === action ? (
                      <kbd className="cp-shortcut-wait">{t("Press keys…")}</kbd>
                    ) : lead ? (
                      <button
                        type="button"
                        className="cp-shortcut-key"
                        title={t("Click to rebind")}
                        onClick={() => {
                          setCapturing(action);
                          setConflict(null);
                        }}
                      >
                        <kbd>{displayChord(lead, MAC)}</kbd>
                      </button>
                    ) : (
                      <span className="cp-shortcut-none">—</span>
                    )}
                    {aliases.map((a, i) => (
                      <kbd key={i} className="cp-shortcut-alias" title={t("Legacy alias")}>
                        {displayChord(a, MAC)}
                      </kbd>
                    ))}
                  </td>
                  <td className="cp-shortcut-ops">
                    {overridden && (
                      <button type="button" className="cp-shortcut-op" onClick={() => resetOne(action)}>
                        {t("Reset")}
                      </button>
                    )}
                    {lead && (
                      <button type="button" className="cp-shortcut-op" onClick={() => unbind(action)}>
                        {t("Unbind")}
                      </button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </Dialog>
  );
}

function otherLabel(action: EditorAction): string {
  return KEY_BINDINGS.find((b) => b.action === action)?.label ?? action;
}
