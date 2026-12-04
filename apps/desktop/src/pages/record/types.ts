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
  // Native capture contract fields (R0+). All optional; the sidecar-era
  // fields above stay valid. See RECORDER-NATIVE-CONTRACT.md.
  schemaVersion?: number;
  sourceId?: string | null;
  systemAudio?: boolean;
  micDeviceId?: string | null;
  cursorFx?: boolean;
  zoomFx?: boolean;
  quality?: "balanced" | "high" | null;
  /// W-070.19 replay buffer: seconds of rolling video kept on disk; 0 = off.
  replayBufferSeconds?: number;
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
  // Native capture additions
  sourceId?: string | null;
  systemAudio?: boolean;
  micDeviceId?: string | null;
  cursorFx?: boolean;
  zoomFx?: boolean;
  quality?: "balanced" | "high" | null;
  replayBufferSeconds?: number;
};

export const DEFAULT_CAPTURE: CaptureConfig = {
  kind: "full",
  display: null,
  audio: true,
  faceCam: false,
  fps: 30,
  area: null,
  sourceId: null,
  systemAudio: false,
  micDeviceId: null,
  cursorFx: false,
  zoomFx: false,
  quality: "balanced",
  replayBufferSeconds: 0,
};

/** UI state → wire spec. A custom area implies a cropped capture; otherwise the display/window is used. */
export function toSpec(c: CaptureConfig): RecordingSpec {
  return {
    display: c.display,
    area: c.kind === "area" ? c.area : null,
    audio: c.audio,
    faceCam: c.faceCam,
    fps: c.fps,
    schemaVersion: 1,
    sourceId: c.sourceId,
    systemAudio: c.systemAudio,
    micDeviceId: c.micDeviceId,
    cursorFx: c.cursorFx,
    zoomFx: c.zoomFx,
    quality: c.quality,
    replayBufferSeconds: c.replayBufferSeconds,
  };
}

// Native capture contract types re-exported from lib/types.ts
export type { CaptureSource, CaptureDevice, MicrophoneDevice, RecorderSources } from "@/lib/types";