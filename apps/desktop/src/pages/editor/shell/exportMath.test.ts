// W-073 P6 — export bitrate/size math vs the Concat spec table
// (concat-spec/06-export.md `target_kbps` / `size_bytes`).
// Run: node --experimental-strip-types apps/desktop/src/pages/editor/shell/exportMath.test.ts
import assert from "node:assert/strict";
import {
  AUDIO_BPS,
  estimatedSizeBytes,
  formatBytes,
  recommendedBitrateMbps,
} from "./exportMath.ts";

// Base ladder by short side (h264, ≤30fps → motion 1.0, factor 1.0).
assert.equal(recommendedBitrateMbps(480, 30, "h264"), 2.5);
assert.equal(recommendedBitrateMbps(720, 30, "h264"), 5);
assert.equal(recommendedBitrateMbps(1080, 30, "h264"), 8);
assert.equal(recommendedBitrateMbps(1440, 30, "h264"), 16);
assert.equal(recommendedBitrateMbps(2160, 30, "h264"), 40);

// Motion: >30.5 fps doubles the base step (×1.5).
assert.equal(recommendedBitrateMbps(1080, 60, "h264"), 12);
assert.equal(recommendedBitrateMbps(1080, 30.0, "h264"), 8);

// Codec factors: hevc 0.6, av1 0.5, vp9 0.8.
assert.equal(recommendedBitrateMbps(1080, 30, "hevc"), 5); // 8×0.6=4.8→5.0
assert.equal(recommendedBitrateMbps(1080, 30, "av1"), 4); // 8×0.5=4.0
assert.equal(recommendedBitrateMbps(1080, 30, "vp9"), 6.5); // 8×0.8=6.4→6.5

// Rounding to 0.5 and the 0.5 floor.
assert.equal(recommendedBitrateMbps(720, 60, "av1"), 4); // 5×1.5×0.5=3.75→4.0
assert.equal(recommendedBitrateMbps(1, 1, "bogus"), 2.5); // unknown codec → factor 1.0

// Size: (video kbps×1000 + 192000) × seconds / 8.
// 8.192 Mbps video + 192k audio for 60s → (8_384_000 × 60)/8 = 62,880,000 B.
assert.equal(estimatedSizeBytes(8192, 60_000), 62_880_000);
assert.equal(AUDIO_BPS, 192_000);
assert.equal(formatBytes(62_880_000), "63 MB");
assert.equal(formatBytes(1_500_000_000), "1.5 GB");
assert.equal(formatBytes(900), "1 KB");
