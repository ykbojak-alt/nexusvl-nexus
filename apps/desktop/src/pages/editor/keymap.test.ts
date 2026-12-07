// W-073 P7 — keymap registry unit tests. Run:
//   node apps/desktop/src/pages/editor/keymap.test.ts
// keymap.ts is self-contained (no React / no "@/..." imports) so Node 26 loads
// it directly via --experimental-strip-types (the repo's existing pattern).
import assert from "node:assert/strict";
import {
  KEY_BINDINGS,
  resolveChord,
  normalizeChord,
  chordFor,
  displayChord,
  actionHint,
  isStubAction,
  type EditorAction,
} from "./keymap.ts";

// Shorthand for building the chord a real KeyboardEvent would normalize to.
const key = (k: string, mods: { ctrl?: boolean; shift?: boolean; alt?: boolean } = {}) =>
  normalizeChord({ key: k, ctrlKey: mods.ctrl, shiftKey: mods.shift, altKey: mods.alt });

// --- Concat-lead bindings resolve correctly -------------------------------
{
  // Ctrl+B = split (Concat).
  assert.equal(resolveChord(key("b", { ctrl: true })), "split", "Ctrl+B → split");
  // B = razor tool (Concat).
  assert.equal(resolveChord(key("b")), "razor-tool", "B → razor-tool");
  // M = mute.
  assert.equal(resolveChord(key("m")), "mute", "M → mute");
  // N = snap toggle.
  assert.equal(resolveChord(key("n")), "snap-toggle", "N → snap-toggle");
  // Q / W = delete left / right.
  assert.equal(resolveChord(key("q")), "delete-left", "Q → delete-left");
  assert.equal(resolveChord(key("w")), "delete-right", "W → delete-right");
  // H = pan tool (Concat) — stubbed: the vim HJKL shuttle keeps H = step-back,
  // so the pan binding is documented but does not shadow the step lead.
  assert.equal(resolveChord(key("h")), "step-back", "H → step-back (vim lead; pan-tool is stubbed)");
  assert.equal(isStubAction("pan-tool"), true, "pan-tool stubbed (H conflicts with shuttle)");
  // V = select tool.
  assert.equal(resolveChord(key("v")), "select-tool", "V → select-tool");
}

// --- File / edit chords -----------------------------------------------
{
  assert.equal(resolveChord(key("s", { ctrl: true })), "save", "Ctrl+S → save");
  assert.equal(resolveChord(key("i", { ctrl: true })), "import", "Ctrl+I → import");
  assert.equal(resolveChord(key("e", { ctrl: true })), "export", "Ctrl+E → export");
  assert.equal(resolveChord(key("c", { ctrl: true })), "copy", "Ctrl+C → copy");
  assert.equal(resolveChord(key("v", { ctrl: true })), "paste", "Ctrl+V → paste");
  assert.equal(resolveChord(key("d", { ctrl: true })), "duplicate", "Ctrl+D → duplicate");
  assert.equal(resolveChord(key("z", { ctrl: true })), "undo", "Ctrl+Z → undo");
  assert.equal(resolveChord(key("z", { ctrl: true, shift: true })), "redo", "Ctrl+Shift+Z → redo");
  assert.equal(resolveChord(key("y", { ctrl: true })), "redo", "Ctrl+Y → redo");
  assert.equal(resolveChord(key("a", { ctrl: true })), "select-all", "Ctrl+A → select-all");
  // Ctrl+= / Ctrl+- zoom.
  assert.equal(resolveChord(key("=", { ctrl: true })), "zoom-in", "Ctrl+= → zoom-in");
  assert.equal(resolveChord(key("+", { ctrl: true })), "zoom-in", "Ctrl++ → zoom-in alias");
  assert.equal(resolveChord(key("-", { ctrl: true })), "zoom-out", "Ctrl+- → zoom-out");
}

// --- LEGACY alias: plain S still splits (preview-axis is a dormant stub) ---
{
  assert.equal(resolveChord(key("s")), "split-at-playhead", "plain S → split (legacy alias)");
  // Concat's S is preview-axis, but it's stubbed this build → must NOT win.
  assert.equal(isStubAction("preview-axis"), true, "preview-axis is stubbed");
  assert.notEqual(resolveChord(key("s")), "preview-axis", "stub S does not shadow the split alias");
}

// --- Stub actions: bound in the table but documented, not shadowing --------
{
  assert.equal(isStubAction("freeze"), true, "freeze stubbed");
  assert.equal(isStubAction("settings"), true, "settings stubbed");
  assert.equal(isStubAction("prev-edit"), true, "prev-edit stubbed");
  // A stubbed free chord still resolves (no alias competes), but flag set.
  assert.equal(resolveChord(key("f")), "freeze", "F → freeze (stub, still dispatched)");
  assert.equal(isStubAction("split"), false, "split is a real action");
}

// --- Modify-with-chord mismatch returns null ------------------------------
{
  assert.equal(resolveChord(key("b", { ctrl: true, shift: true })), null, "Ctrl+Shift+B unbound");
  assert.equal(resolveChord(key("x")), null, "X unbound");
  assert.equal(resolveChord(key("Space")), "play-pause", "Space → play-pause");
}

// --- normalizeChord modifiers: ctrl || meta both → ctrl -------------------
{
  assert.deepEqual(normalizeChord({ key: "S", metaKey: true }), { ctrl: true, shift: false, alt: false, key: "s" });
  assert.deepEqual(normalizeChord({ key: "S", ctrlKey: true }), { ctrl: true, shift: false, alt: false, key: "s" });
  // Multi-char named keys are preserved; single chars lowercased.
  assert.equal(normalizeChord({ key: "ArrowLeft" }).key, "ArrowLeft");
  assert.equal(normalizeChord({ key: "?" }).key, "?");
}

// --- display / hints -----------------------------------------------------
{
  assert.equal(displayChord(chordFor("split")!), "Ctrl+B", "split hint = Ctrl+B");
  assert.equal(displayChord(chordFor("razor-tool")!), "B", "razor hint = B");
  assert.equal(displayChord(chordFor("step-back")!), "←", "step-back lead = ←");
  assert.equal(displayChord(chordFor("step-back")!, true), "←", "step-back mac = ←");
  assert.equal(displayChord(chordFor("save")!, true), "⌘+S", "save hint on mac = ⌘S");
  assert.equal(actionHint("export"), "Ctrl+E", "actionHint(export) = Ctrl+E");
}

// --- Table hygiene: no accidental duplicate LEADING chords ----------------
{
  const seen = new Map<string, EditorAction>();
  for (const b of KEY_BINDINGS) {
    if (b.stub) continue; // stubs may share a chord with a real alias on purpose
    const sig = `${!!b.chord.ctrl}|${!!b.chord.shift}|${!!b.chord.alt}|${b.chord.key}`;
    const prev = seen.get(sig);
    // Same action may bind two chords (e.g. Delete/Backspace) — that's fine.
    if (prev !== undefined) assert.equal(prev, b.action, `chord ${sig} bound to two actions: ${prev} vs ${b.action}`);
    else seen.set(sig, b.action);
  }
}

console.log("keymap.test.ts: all assertions passed");
