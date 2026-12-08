// W-073 P7 — Concat-parity keymap registry (batch 1).
//
// Single source of truth for editor shortcuts: Concat's binding is the LEADING
// bind; our pre-Concat gesture stays as an ALIAS so existing muscle memory
// keeps working. A future rebind UI changes the tables here (or overrides
// them) — the handler in Editor.tsx resolves key → `EditorAction`, it never
// hardcodes a key.
//
// Pure + dependency-free so it runs under plain `node` for unit tests
// (keymap.test.ts) and under the React app alike.
//
// Refs: D:\research\concat-spec\07-keymap.md (Concat v0.2.13), 16a-gapcheck.md.
//
// CONFLICT NOTES (see the report):
// - `S`: Concat = preview-axis, ours = split. preview-axis has no engine
//   feature yet this build, so its binding is marked `stub` — a stub LEADING
//   chord does NOT shadow a real ALIAS. Result: plain `S` still splits today
//   (alias), and flipping `stub` off later reclaims `S` for preview-axis with
//   no handler change. split keeps Ctrl+B (Concat) regardless.
// - `H`: Concat = pan tool, ours (with a preview open) = shuttle-back. The
//   handler keeps HJKL inside the transport block; `H` = pan tool otherwise.

/** Every keymap action the editor dispatches. */
export type EditorAction =
  // --- transport ---
  | "play-pause"
  | "step-back"
  | "step-forward"
  | "shuttle-back"
  | "shuttle-forward"
  | "shuttle-stop"
  | "start"
  | "end"
  | "prev-edit"
  | "next-edit"
  // --- view ---
  | "snap-toggle"
  | "preview-axis"
  | "zoom-in"
  | "zoom-out"
  // --- edit ---
  | "undo"
  | "redo"
  | "select-all"
  | "copy"
  | "paste"
  | "duplicate"
  | "split"
  | "split-at-playhead"
  | "delete"
  | "ripple-delete"
  | "delete-left"
  | "delete-right"
  | "freeze"
  | "mute"
  | "nudge-left"
  | "nudge-right"
  // --- file ---
  | "save"
  | "import"
  | "export"
  | "settings"
  // --- tools ---
  | "razor-tool"
  | "pan-tool"
  | "select-tool"
  // --- misc ---
  | "cheatsheet";

/** Platform-agnostic chord: modifiers in fixed order + a normalized key.
 *  `key` is the LOWERCASED printable char, or a named key ("Space","Delete",
 *  "Backspace","Home","End","ArrowLeft","ArrowRight","ArrowUp","ArrowDown",
 *  "=","-","+",","). */
export type Chord = { ctrl?: boolean; shift?: boolean; alt?: boolean; key: string };

/** One binding row. `stub` = the target action is not a real engine feature in
 *  this build; a stubbed LEADING chord yields to a real alias (see notes). */
export type KeyBinding = {
  action: EditorAction;
  /** Leading (Concat) chord. */
  chord: Chord;
  /** Legacy alias chord kept for back-compat (e.g. plain `S` = split). */
  alias?: Chord;
  /** i18n key describing the action (exists in en/ru + all locales). */
  label: string;
  /** Action not implemented yet — its chord does not shadow a real alias. */
  stub?: boolean;
};

const K = (key: string, mods: Omit<Chord, "key"> = {}): Chord => ({ ...mods, key });

/**
 * The binding table. Order is cosmetic; `resolveChord` applies the stub/alias
 * precedence regardless of order.
 */
export const KEY_BINDINGS: KeyBinding[] = [
  // --- transport (global) ---
  { action: "play-pause", chord: K("Space"), label: "Play / pause" },
  { action: "step-back", chord: K("ArrowLeft"), label: "Step one frame" },
  { action: "step-forward", chord: K("ArrowRight"), label: "Step one frame" },
  { action: "start", chord: K("Home"), label: "Jump to start" },
  { action: "end", chord: K("End"), label: "Jump to end" },
  // vim shuttle (kept from W-070.24): h/j/k/l mirror the transport row.
  { action: "step-back", chord: K("h"), label: "Step one frame" },
  { action: "step-forward", chord: K("j"), label: "Step one frame" },
  { action: "shuttle-forward", chord: K("l"), label: "Shuttle forward (1×→2×→4×)" },
  { action: "shuttle-back", chord: K("j", { shift: true }), label: "Shuttle backward (−1×→−4×)" },
  { action: "shuttle-stop", chord: K("k"), label: "Pause" },
  // Concat: ↑/↓ jump edit-to-edit. Not implemented yet → stub (documented only).
  { action: "prev-edit", chord: K("ArrowUp"), label: "Previous edit point", stub: true },
  { action: "next-edit", chord: K("ArrowDown"), label: "Next edit point", stub: true },

  // --- view ---
  { action: "snap-toggle", chord: K("n"), label: "Snap to clip edges" },
  // Concat: S = preview-axis. Stubbed: no axis overlay in this build, so the
  // plain-S gesture falls through to the split alias (keeps current behavior).
  { action: "preview-axis", chord: K("s"), label: "Toggle preview axis", stub: true },
  { action: "zoom-in", chord: K("=", { ctrl: true }), label: "Zoom in" },
  { action: "zoom-in", chord: K("+", { ctrl: true }), label: "Zoom in" },
  { action: "zoom-out", chord: K("-", { ctrl: true }), label: "Zoom out" },

  // --- edit ---
  { action: "undo", chord: K("z", { ctrl: true }), label: "Undo" },
  { action: "redo", chord: K("z", { ctrl: true, shift: true }), label: "Redo" },
  { action: "redo", chord: K("y", { ctrl: true }), label: "Redo" },
  { action: "select-all", chord: K("a", { ctrl: true }), label: "Select all" },
  { action: "copy", chord: K("c", { ctrl: true }), label: "Copy" },
  { action: "paste", chord: K("v", { ctrl: true }), label: "Paste" },
  { action: "duplicate", chord: K("d", { ctrl: true }), label: "Duplicate" },
  // Concat: Ctrl+B splits the selection (or everything under the playhead).
  { action: "split", chord: K("b", { ctrl: true }), label: "Split" },
  // LEGACY: plain S used to split the primary clip. Kept as an alias so the
  // current gesture keeps working while Concat's Ctrl+B leads.
  { action: "split-at-playhead", chord: K("s"), label: "Split at playhead" },
  { action: "delete", chord: K("Delete"), label: "Delete" },
  { action: "delete", chord: K("Backspace"), label: "Delete" },
  { action: "ripple-delete", chord: K("Delete", { shift: true }), label: "Ripple delete" },
  { action: "ripple-delete", chord: K("Backspace", { shift: true }), label: "Ripple delete" },
  { action: "delete-left", chord: K("q"), label: "Delete left" },
  { action: "delete-right", chord: K("w"), label: "Delete right" },
  // Concat: F = freeze frame. Stubbed: no freeze feature in this build.
  { action: "freeze", chord: K("f"), label: "Freeze frame", stub: true },
  { action: "mute", chord: K("m"), label: "Mute" },
  { action: "nudge-left", chord: K("ArrowLeft", { alt: true }), label: "Nudge clip" },
  { action: "nudge-right", chord: K("ArrowRight", { alt: true }), label: "Nudge clip" },

  // --- file ---
  { action: "save", chord: K("s", { ctrl: true }), label: "Save" },
  { action: "import", chord: K("i", { ctrl: true }), label: "Import media" },
  { action: "export", chord: K("e", { ctrl: true }), label: "Export" },
  // Concat: Ctrl+, = settings. No settings panel in the editor yet → stub.
  { action: "settings", chord: K(",", { ctrl: true }), label: "Settings", stub: true },

  // --- tools ---
  { action: "razor-tool", chord: K("b"), label: "Razor" },
  // Concat: H = pan tool. Conflicts with the vim HJKL shuttle (H = step-back
  // while a preview is open). The handler keeps H in the transport block, so
  // the pan binding is a documented stub (not shadowing the step-back lead).
  { action: "pan-tool", chord: K("h"), label: "Pan tool", stub: true },
  { action: "select-tool", chord: K("v"), label: "Select" },

  // --- misc ---
  { action: "cheatsheet", chord: K("?"), label: "Keyboard shortcuts" },
];

/** Normalize a KeyboardEvent-ish object into a comparable `Chord`. Printable
 *  keys lowercase; named keys keep their `key` spelling. */
export function normalizeChord(e: {
  key: string;
  ctrlKey?: boolean;
  metaKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
}): Chord {
  // ctrl and meta are the same primary modifier (⌘ on mac == Ctrl elsewhere).
  const ctrl = !!(e.ctrlKey || e.metaKey);
  const raw = e.key;
  // Keep multi-char named keys as-is; lowercase single printable chars.
  const key = raw.length === 1 ? raw.toLowerCase() : raw;
  return { ctrl, shift: !!e.shiftKey, alt: !!e.altKey, key };
}

function chordsEqual(a: Chord, b: Chord): boolean {
  return (
    !!a.ctrl === !!b.ctrl &&
    !!a.shift === !!b.shift &&
    !!a.alt === !!b.alt &&
    a.key === b.key
  );
}

/**
 * Resolve a chord to the action it triggers, or null.
 *
 * Precedence:
 *   1. LEADING chords of non-stub bindings (a real feature always wins);
 *   2. ALIAS chords (legacy gestures — e.g. plain `S` = split);
 *   3. LEADING chords of `stub` bindings (not-yet-implemented, so last).
 *
 * This makes `S` split today (step 2) while the table documents Concat's
 * S = preview-axis (step 3, dormant) — see the file header.
 */
export function resolveChord(chord: Chord): EditorAction | null {
  // Overrides replace each row's leading chord (null = unbound); aliases
  // always stay live — they are the legacy path, not the user binding.
  for (const b of KEY_BINDINGS) {
    const c = effectiveChord(b);
    if (!b.stub && c && chordsEqual(c, chord)) return b.action;
  }
  for (const b of KEY_BINDINGS) if (b.alias && chordsEqual(b.alias, chord)) return b.action;
  // A plain-S alias and preview-axis share the chord; the alias above already
  // won, so this pass only catches stubbed chords that have no alias.
  for (const b of KEY_BINDINGS) {
    const c = effectiveChord(b);
    if (b.stub && c && chordsEqual(c, chord)) return b.action;
  }
  return null;
}

/** True when the action is a stub (bound in the table but not implemented). */
export function isStubAction(action: EditorAction): boolean {
  return KEY_BINDINGS.some((b) => b.action === action && b.stub);
}

/** Look up the leading chord for an action (for menu hints / display). */
export function chordFor(action: EditorAction): Chord | null {
  const b = KEY_BINDINGS.find((x) => x.action === action);
  return b ? effectiveChord(b) : null;
}

// ---- user rebinds (W-073 P7) ----
// Overrides live in localStorage and are applied on top of KEY_BINDINGS:
// `action → chord` replaces the leading chord of every row for that
// action; `null` unbinds it. Aliases are never overridden (they are the
// back-compat path, not the user's binding).

export type KeyOverrides = Partial<Record<EditorAction, Chord | null>>;

const OVERRIDES_KEY = "nexusvl.editor.keymap.v1";

let overrides: KeyOverrides = {};

/** Replace the live override table (call at app/editor mount). */
export function setKeyOverrides(next: KeyOverrides): void {
  overrides = next ?? {};
}

export function getKeyOverrides(): KeyOverrides {
  return overrides;
}

/** Load persisted overrides; corrupt/missing storage → {}. */
export function loadKeyOverrides(): KeyOverrides {
  try {
    const raw = globalThis.localStorage?.getItem(OVERRIDES_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as KeyOverrides;
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

export function saveKeyOverrides(next: KeyOverrides): void {
  overrides = next ?? {};
  try {
    globalThis.localStorage?.setItem(OVERRIDES_KEY, JSON.stringify(overrides));
  } catch {
    /* storage unavailable — overrides stay in-memory */
  }
}

/** Effective leading chord for a binding row (override-aware). */
function effectiveChord(b: KeyBinding): Chord | null {
  if (Object.prototype.hasOwnProperty.call(overrides, b.action)) {
    return overrides[b.action] ?? null;
  }
  return b.chord;
}

/** Human-readable chord, e.g. "Ctrl+B", "Shift+Alt+←". `mac` swaps Ctrl→⌘.
 *  Modifier order matches Concat `display`: ctrl → alt → shift. */
export function displayChord(chord: Chord, mac = false): string {
  const parts: string[] = [];
  if (chord.ctrl) parts.push(mac ? "⌘" : "Ctrl");
  if (chord.alt) parts.push(mac ? "⌥" : "Alt");
  if (chord.shift) parts.push(mac ? "⇧" : "Shift");
  const named: Record<string, string> = {
    Space: "Space",
    ArrowLeft: "←",
    ArrowRight: "→",
    ArrowUp: "↑",
    ArrowDown: "↓",
    Delete: "Del",
    Backspace: "Backspace",
    Home: "Home",
    End: "End",
  };
  parts.push(named[chord.key] ?? chord.key.toUpperCase());
  return parts.join("+");
}

/** Display string for an action's leading chord ("" when unbound). */
export function actionHint(action: EditorAction, mac = false): string {
  const c = chordFor(action);
  return c ? displayChord(c, mac) : "";
}
