


export type JobState = "queue" | "run" | "pause" | "done" | "failed";
export type Phase = "probe" | "pick" | "dl" | "merge" | "post" | "done";
export type Engine = "yt-dlp" | "aria2" | "M3U8";

export type SegState = 0 | 1 | 2 | 3 | 4;

export type LogLine = [number, string, "" | "warn" | "err"];

export type Variant = { r: string; p: string; b: number; mb: number };

export type ErrorCode =
  | "need_login"
  | "need_verify"
  | "drm"
  | "geo"
  | "blocked"
  | "unavailable"
  | "unsupported"
  | "no_media"
  | "live_upcoming"
  | "live"
  | "rate_limited"
  | "network"
  | "disk"
  | "tool"
  | "unknown";





export type Failure = { code: ErrorCode; message: string; raw?: string; action?: string; next?: string; startsAt?: number; site?: string; reason?: string; brief?: string };


export type Entry = { id: string; title: string; dur?: number | null; thumb?: string | null; url: string; n: number; item?: number };

export type Job = {
  id: number;
  title: string;

  untitled?: boolean;

  probeAt?: number;

  src: string;
  url: string;
  plat?: string;
  eng: Engine;
  fmt: string;
  dur: string;
  thumb?: string;
  audio: boolean;
  /** MB */
  size: number;
  got: number;
  /** MB/s */
  speed: number;
  state: JobState;
  phase: Phase;
  pri: number;

  boost: boolean;
  err?: string;
  when?: string;
  doneAt?: number;
  log: LogLine[];
  segs?: SegState[];
  tries?: number[];
  vars?: Variant[];
  vIdx: number;

  pickUntil?: number;

  merge: number;
  path?: string;
  assetId?: number;
  fail?: Failure;

  choose?: boolean;
  entries?: Entry[];

  playlist?: { id: string; url: string; count?: number; index?: number };

  live?: boolean;


  rec?: { since: number; until?: number; raw?: string; out?: string; secs?: number; stopping?: boolean; interrupted?: boolean; max?: number; full?: boolean };

  retryAt?: number;

  from?: string;
};

export type Settings = {
  concurrency: number;
  threads: number;
  clipboard: boolean;
  mcpOn: boolean;
  comfyuiUrl?: string;
  adv: boolean;
  toolsOff: string[];
  pickSeconds: number;
  whisperModel: string;

  llmBaseUrl: string;
  llmModel: string;

  llmApiKey?: string;

  llmKeyHint?: string;

  llmVision?: string;

  aiAutoCategorize?: boolean;

  aiSendCovers?: boolean;

  ttsProvider?: string;
  ttsVoice?: string;
  ttsApiKey?: string;
  ttsKeyHint?: string;
  ttsLocalUrl?: string;
  ttsLocalModel?: string;
  ttsVoiceRef?: string;
  ytdlpPath: string;
  ffmpegPath: string;
  aria2Path?: string;
  pythonPath: string;
  ytdlpUseAria2?: boolean;
  saveDir: string;
  browser: string;
  jsRuntimePath?: string;
  autoUpdate?: boolean;

  appAutoUpdate?: boolean;
  proxyMode?: "system" | "none" | "manual";
  proxyUrl?: string;

  cookiesFromBrowser?: string;

  language?: string;

  theme?: string;

  recorderEnabled?: boolean;

  recorderBin?: string;

  /** OS-wide record toggle accelerator ("" = off); applied by hotkey.rs. */
  recorderHotkey?: string;
};

/// One screen recording kept in the library, as stored by the backend.
export type ScreenRecording = {
  id: number;
  path: string;
  assetId?: number | null;
  title: string;
  startedAt: number;
  durationMs: number;
  bytes: number;
  /** A .srt/.vtt subtitle file sits next to the video (transcription ran). */
  hasSubtitles: boolean;
  /** Project recordings only: the project manifest indexes a camera track. */
  hasCamera?: boolean;
  /** Project thumbnail path (files.thumbnail in project.json), when present. */
  thumbnail?: string | null;
  /** Project dir id (`projects/<id>`) — present only for project recordings;
   * this is the `projectId` the editor commands expect (NOT `id`, the DB row). */
  projectId?: string | null;
  /** M4: true if this recording has been imported into the library (assetId set). */
  imported?: boolean;
};

/// recorder_status payload.
export type RecorderStatus = {
  enabled: boolean;
  status?: { state: "idle" | "recording" | "unavailable"; started_at?: number; reason?: string };
  /** W-070.19b: rolling replay buffer can be saved without stopping. */
  replayAvailable?: boolean;
  /** M3: local speech-recognition readiness (faster-whisper component + model). */
  whisper?: { available: boolean; model: string; modelReady: boolean };
  /** W-REC-R0: whether a native capture backend is compiled in. */
  native?: boolean;
  /** W-REC-R0: sources list if native backend available. */
  sources?: {
    supported: boolean;
    native: boolean;
    backend?: string;
    hasPermission?: boolean;
    sources: { id: string; kind: "display" | "window" | "device"; title: string; width: number; height: number; isPrimary: boolean; thumbnail?: string }[];
    devices: { deviceId: string; label: string }[];
    microphones: { deviceId: string; label: string }[];
  };
};

/// W-REC-PERM-IMPL (ARCH-wrecpermimpl §2): permission states, snake_case on the wire.
export type PermissionState =
  | "granted"
  | "denied"
  | "not_determined"
  | "restricted"
  | "not_applicable"
  | "unknown";

export type PermissionKind = "screen_capture" | "microphone" | "camera" | "source_picker_consent";

export type RecoveryAction =
  | "request_permission"
  | "open_settings"
  | "relaunch"
  | "reselect_source"
  | "disable_mic"
  | "disable_camera"
  | "none";

export type SourceAvailability = "available" | "requires_permission" | "requires_picker" | "unavailable";

export type RecorderPermissionItem = {
  state: PermissionState;
  required: boolean;
  canRequest: boolean;
  canOpenSettings: boolean;
  needsRestartAfterGrant: boolean;
  detail?: string | null;
};

/// recorder_permissions response / recorder_sources.permissions payload.
export type RecorderPermissionSnapshot = {
  schemaVersion: number;
  platform: string;
  nativeAvailable: boolean;
  backend?: string;
  screenCapture: RecorderPermissionItem;
  microphone: RecorderPermissionItem;
  camera: RecorderPermissionItem;
  sourcePickerConsent: RecorderPermissionItem;
  canEnumerateSources: boolean;
  canPickArea: boolean;
  canCaptureSystemAudio: boolean;
  canCaptureMicrophone: boolean;
  canExcludeOwnWindows: boolean;
  hasPermission: boolean;
};

/// Structured recorder_start rejection (ARCH-wrecpermimpl §4).
export type RecorderStartError = {
  code:
    | "permission_denied"
    | "permission_not_determined"
    | "permission_restart_required"
    | "picker_cancelled"
    | "source_unavailable"
    | "device_unavailable"
    | "unsupported"
    | "busy"
    | "invalid_spec"
    | "internal";
  permission?: PermissionKind;
  message: string;
  recovery?: RecoveryAction;
  platform?: string;
  detail?: string;
};

/// W-REC-R0 native capture contract — mirrors crates/nexusvl-recorder/src/model.rs.
export type CaptureSourceKind = "display" | "window" | "device";

export type CaptureSource = {
  id: string;
  kind: CaptureSourceKind;
  title: string;
  width: number;
  height: number;
  isPrimary: boolean;
  thumbnail?: string;
  /** W-REC-PERM-IMPL additive availability fields (always present on the wire). */
  available: boolean;
  availability: SourceAvailability;
  reason?: string | null;
};

export type CaptureDevice = { deviceId: string; label: string };
export type MicrophoneDevice = { deviceId: string; label: string };
export type QualityPreset = "balanced" | "high";

/// recorder_sources payload. `supported:false` = no native backend on this build.
export type RecorderSources = {
  supported: boolean;
  native: boolean;
  /// Backend id when supported (e.g. "windows-wgc"); absent on the stub.
  backend?: string;
  hasPermission?: boolean;
  /** W-REC-PERM-IMPL additive permission snapshot. */
  permissions?: RecorderPermissionSnapshot;
  sources: CaptureSource[];
  devices: CaptureDevice[];
  microphones: MicrophoneDevice[];
  /// Source id of the source currently selected in the UI (e.g. "display:1").
  sourceId?: string | null;
};

/// recorder_config response: validated spec → resolved backend config.
export type RecorderConfigResult = {
  ok: boolean;
  schemaVersion: number;
  /// Whether a native capture backend is available in this build.
  native?: boolean;
  config: {
    sourceId: string;
    crop: { x: number; y: number; w: number; h: number } | null;
    fps: number;
    showCursor: boolean;
    systemAudio: boolean;
    microphone: boolean;
    micDeviceId: string | null;
    quality: QualityPreset | null;
  };
};

/// One timed mark on a recording (text label or highlight box), stored in
/// `<name>.annotations.json` next to the video. Times are ms; endMs null = until the end.
export type Annotation = {
  id: string;
  kind: "text" | "box";
  startMs: number;
  endMs: number | null;
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
  size: number;
  color: string;
  filled: boolean;
};


export type Sniffed = {
  t: string;
  m: string;
  host: string;
  url: string;

  i: string;
  page_url: string;
  page_title: string;
  size?: number | null;
  content_type?: string | null;
  variants: string[];
  headers: Record<string, string>;
  at: number;
};

export type Preset = { name: string; steps: string[]; agent: boolean; dir?: string };

export type AddRequest = {
  url: string;
  quality?: string | null;
  format?: string | null;
  audio_only?: boolean;
  preset?: string | null;
  output_dir?: string | null;
  page_url?: string | null;
  page_title?: string | null;
  headers?: Record<string, string>;
  from_sniff?: boolean;
  origin?: string;

  record_live?: boolean;

  cookies?: unknown[];
  user_agent?: string | null;
};


export type TaskStatus = {
  id: number;
  kind: string;
  title: string;
  assetId?: number;
  pct: number;
  st: "run" | "ok" | "err" | "cancel";
  result?: unknown;
  err?: string;
  note?: string;
  eta?: number;

  src?: string;
};


export type CallRecord = { id: number; at: number; who: string; tool: string; args: unknown; st: "run" | "ok" | "err"; res?: unknown; ms?: number | null };


export type Category = { id: number; name: string; desc: string; sort: number; by: "ai" | "user" | string; count: number };

export type Boot = {

  systemLang?: string;

  lang?: string;
  settings: Settings;
  jobs: Job[];
  sniffed: Sniffed[];
  presets: Preset[];
  libraryCount: number;

  categories?: Category[];
  tools: { name: string; label: string }[];
  calls: CallRecord[];
  mcpCommand: unknown;
};

export type NexusVLEvent =
  | { type: "job"; job: Job }
  | { type: "job_removed"; id: number }
  | { type: "finished"; id: number; title: string; path: string; asset_id?: number | null }
  | { type: "library" }
  | { type: "agent_call"; call: CallRecord }
  | { type: "sniffed"; item: Sniffed }
  | { type: "clipboard"; url: string }
  | { type: "task"; task: TaskStatus }
  | { type: "settings"; settings: Settings }

  | { type: "preset_step"; task: number; step: { index: number; step: string; status: "run" | "ok" | "skip" | "err"; detail: string; output?: string } }

  | { type: "login"; state: "open" | "done" | "closed"; site: string; name: string; kind: "login" | "verify"; jobs: number[]; retried: number; how?: "login" | "verify" | null }

  | { type: "notice"; key: string; title: string; text: string }

  | { type: "remote" }

  | { type: "app_update"; status: AppUpdateStatus };

/** ComfyUI episode runner events, streamed on their own `nexusvl://comfy` channel. */
export type RunEvent = {
  type: "run";
  run_id: string;
  status: string;
  done: number;
  total: number;
  note?: string | null;
  /** Clips that ended in error so far (additive — not always present). */
  failed?: number;
  /** Recent unique error strings for the run (additive — not always present). */
  errors?: string[];
};

export type ComfyEvent =
  | RunEvent
  | {
      type: "clip";
      run_id: string;
      first: string;
      last: string;
      variant: number;
      status: "queued" | "uploading" | "running" | "retrying" | "done" | "error";
      progress?: { value: number; max: number; node?: string | null };
      attempt?: number;
      seed?: number;
      error?: string | null;
    };

/** Previous run persisted in the out dir (comfyui_last_run). */
export type LastRun = {
  run_id: string;
  started_at: number;
  updated_at: number;
  status: string;
  done: number;
  total: number;
  failed: number;
  errors: string[];
};


export type AppUpdateStatus = {
  current: string;
  state: "idle" | "checking" | "downloading" | "ready" | "available" | "installing";

  latest?: string | null;

  progress?: number | null;
  lastCheck?: number | null;

  error?: { step: "check" | "download" | "install"; message: string; at: number } | null;

  blocked?: "dmg" | "translocated" | "readonly" | "no_pkexec" | "unsupported" | "test" | null;
  kind: "app" | "nsis" | "appimage" | "deb" | "unknown";

  updatedFrom?: string | null;

  installOnQuit: boolean;
  auto: boolean;
};


export type RemoteDevice = { id: string; name: string; platform: "ios" | "android" | "other"; pairedAt: number; lastSeen?: number; online: boolean };


export type RemoteStatus = { enabled: boolean; running: boolean; port?: number | null; hosts: string[]; name: string; error?: string; devices: RemoteDevice[] };



export type RemotePairing = { uri: string; code: string; expiresAt: number; void: boolean; left: number };


export type DepStatus = { key: "ytdlp" | "ffmpeg" | "aria2" | "deno" | "whisper" | string; ok: boolean; version?: string; path?: string; source?: string; models?: string[] };


export type McpClient = { name: string; connected: boolean; [k: string]: unknown };




export type LoginSite = { site: string; name: string; state: "in" | "verified" | "out"; note?: string; gain?: string; at?: number | null };


export type LoginBarState = {
  kind: "login" | "verify";
  site: string;
  name: string;

  host: string;
  secure: boolean;

  waiting: number;

  auto: boolean;

  lang?: string;
};


export type JsRuntime = { kind: string; path: string; source: "custom" | "bundled" | "system" | string };


export type EngineStatus = {
  version?: string | null;

  source?: string;
  path?: string | null;
  bundled?: string | null;
  autoUpdate?: boolean;
  checking?: boolean;
  active?: string | null;
  previous?: string | null;
  latest?: string | null;

  lastCheck?: number | null;
  lastResult?: string | null;
  lastError?: string | null;
  bad?: string[];
  log?: [number, string][];
  jsRuntime?: JsRuntime | null;
};


export type EngineReport = {
  result: "updated" | "latest" | "skipped" | "rejected" | "failed";
  message: string;
  current?: string | null;
  latest?: string | null;
  active?: string | null;
  steps: string[];
};


export type ProxyStatus = {
  mode: "system" | "manual" | "none" | string;
  http?: string | null;
  https?: string | null;
  noProxy?: string[];
  pac?: boolean;
  system?: { http?: string | null; https?: string | null; socks?: string | null; exceptions?: string[]; pac?: boolean } | null;

  aria2?: boolean;
};

// ---------------------------------------------------------------------------
// Text clips (engine 65b95fc): a `kind:"text"` layer clip carries this inline
// payload; styles live in `tracks.textClipStyles` keyed by name. Mirrors the
// engine's `document::TextClip` + `captions::CaptionStyle` (serde camelCase).
// ---------------------------------------------------------------------------

/** ASS numpad alignment 1–9 (5 = middle-center at the anchor point). */
export type TextAlign = 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;

/** Inline text payload for a text-layer clip. `x`/`y` are canvas px. */
export type TextClip = {
  text: string;
  style: string | null;
  align: TextAlign | null;
  x: number | null;
  y: number | null;
};

/** Caption/text style block (font, color, outline, shadow, layout). */
export type CaptionStyle = {
  fontFamily: string | null;
  fontSizePx: number;
  color: string;
  outlineColor: string;
  outlinePx: number;
  shadowPx: number;
  bottomMarginPct: number;
  maxWidthPct: number;
  bold: boolean;
  italic: boolean;
};

export const DEFAULT_CAPTION_STYLE: CaptionStyle = {
  fontFamily: null,
  fontSizePx: 42,
  color: "#FFFFFF",
  outlineColor: "#000000",
  outlinePx: 2,
  shadowPx: 1,
  bottomMarginPct: 8,
  maxWidthPct: 90,
  bold: false,
  italic: false,
};
