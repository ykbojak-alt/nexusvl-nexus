// W-073 P6 — Concat export math (spec 06-export.md), pure helpers shared by
// ExportSheet and its node test. No React/i18n imports so
// `node --experimental-strip-types` can exercise them directly.

/** Audio bitrate the engine muxes alongside video (Concat AUDIO_BPS). */
export const AUDIO_BPS = 192_000;

/** Codec table rows that carry a Concat `size_factor` for bitrate math. */
export const CODEC_SIZE_FACTORS: Record<string, number> = {
  h264: 1.0,
  hevc: 0.6,
  av1: 0.5,
  vp9: 0.8,
};

/**
 * Concat `target_kbps` recommendation: base by short side
 * (≤480→2.5, ≤720→5, ≤1080→8, ≤1440→16, else 40 Mbps), ×1.5 motion above
 * 30 fps, × codec size factor, rounded to 0.5 Mbps, min 0.5.
 * No 10-bit/HDR path yet, so the `deep` factor stays 1.0.
 */
export function recommendedBitrateMbps(shortSide: number, fps: number, codecId: string): number {
  const base = shortSide <= 480 ? 2.5 : shortSide <= 720 ? 5 : shortSide <= 1080 ? 8 : shortSide <= 1440 ? 16 : 40;
  const motion = fps > 30.5 ? 1.5 : 1.0;
  const factor = CODEC_SIZE_FACTORS[codecId] ?? 1.0;
  const mbps = base * motion * factor;
  return Math.max(0.5, Math.round(mbps * 2) / 2);
}

/** Concat `size_bytes`: (video + 192 kbps audio) × duration / 8. */
export function estimatedSizeBytes(videoKbps: number, durationMs: number): number {
  return ((videoKbps * 1000 + AUDIO_BPS) * (durationMs / 1000)) / 8;
}

export function formatBytes(bytes: number): string {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(0)} MB`;
  return `${(bytes / 1e3).toFixed(0)} KB`;
}
