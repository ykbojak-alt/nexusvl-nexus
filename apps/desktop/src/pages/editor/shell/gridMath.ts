// Shell grid sizing (W-073-P2g follow-up): the media bin and inspector are
// user-resizable (each up to 560px), but the persisted widths must never sum
// past the viewport — at the 640px window minimum (tauri.conf minWidth) two
// 560px columns would collapse the centre pane (preview + timeline) to zero.
// These helpers keep the centre usable by sharing the shortfall between the
// two side columns proportionally.

/** Minimum width the centre pane keeps before the side columns shrink. */
export const CENTER_MIN_PX = 280;

/**
 * Clamp the two side columns (media bin, inspector) so the centre pane never
 * drops below `centerMin`. `availPx` is the shell content width minus the
 * column gaps. When the requested widths fit they are returned unchanged;
 * otherwise both shrink by the same factor (their relative sizes preserved).
 */
export function clampSideColumns(
  mediaW: number,
  inspW: number,
  availPx: number,
  centerMin: number = CENTER_MIN_PX,
): [number, number] {
  const budget = Math.max(0, availPx - centerMin);
  const total = mediaW + inspW;
  if (total <= budget || total <= 0) return [mediaW, inspW];
  const k = budget / total;
  return [Math.floor(mediaW * k), Math.floor(inspW * k)];
}
