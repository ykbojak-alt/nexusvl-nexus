// Shared types for the Record page and its sub-components.
// RecordingSpec / Rect mirror crates/nexusvl-recorder/src/model.rs (camelCase on the wire),
// kept here so the UI never imports Rust crate types.

export type Rect = { x: number; y: number; w: number; h: number };

/** What to record — the payload of `recorder_start`, matching the sidecar protocol. */
export type RecordingSpec = {
  /** Display name to capture; null = primary display. */
  display: string | null;
  /** Capture only this area; null = full display / window. */
  area: Rect | null;
  /** Record the microphone. */
  audio: boolean;
  /** Overlay the camera as a picture-in-picture track. */
  faceCam: boolean;
  /** Target frame rate; 0 = sidecar default. */
  fps: number;
};

export type CaptureKind = "full" | "window" | "area";

/** The UI state behind RecordingSpec — what the Capture options card edits. */
export type CaptureConfig = {
  kind: CaptureKind;
  display: string | null;
  audio: boolean;
  faceCam: boolean;
  fps: number;
  area: Rect | null;
};

export const DEFAULT_CAPTURE: CaptureConfig = {
  kind: "full",
  display: null,
  audio: true,
  faceCam: false,
  fps: 30,
  area: null,
};

/** UI state → wire spec. A custom area implies a cropped capture; otherwise the display/window is used. */
export function toSpec(c: CaptureConfig): RecordingSpec {
  return {
    display: c.display,
    area: c.kind === "area" ? c.area : null,
    audio: c.audio,
    faceCam: c.faceCam,
    fps: c.fps,
  };
}
