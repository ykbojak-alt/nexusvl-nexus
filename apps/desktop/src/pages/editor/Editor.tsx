import { t } from "@/i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Select, type SelectOption } from "@/components/ui/select";
import { go, useRoute } from "@/lib/route";
import { notify } from "@/lib/notify";

export function Editor() {
  const route = useRoute();
  const projectId = route.params.get("projectId") ?? "";

  const [project, setProject] = useState<Project | null>(null);
  const [meta, setMeta] = useState<ProjectMeta | null>(null);
  const [assetId, setAssetId] = useState<number | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [transcribing, setTranscribing] = useState(false);
  const [transcribeDone, setTranscribeDone] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [exportPreset, setExportPreset] = useState("mp4-1080p30-balanced");
  const [exportDone, setExportDone] = useState(false);
  const [exportOutput, setExportOutput] = useState<string | null>(null);

  const loadProject = useCallback(async () => {
    if (!projectId) {
      setLoading(false);
      return;
    }
    try {
      setLoading(true);
      const proj = await invoke<Project>("recorder_project_get", { projectId });
      setProject(proj);
      const m = await invoke<ProjectMeta>("recorder_project_meta_get", { projectId });
      setMeta(m);
      // Try to find the asset_id for the screen.mp4
      try {
        const aid = await invoke<number | null>("recorder_project_asset_id", { projectId });
        if (aid) setAssetId(aid);
      } catch {
        // ignore, asset_id may not be available
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    void loadProject();
  }, [loadProject]);

  const handleBack = () => go("library");

  const handleTranscribe = useCallback(async () => {
    if (!projectId || transcribing) return;
    try {
      setTranscribing(true);
      await invoke("recorder_project_transcribe", { projectId, lang: null });
      setTranscribeDone(true);
      notify(t("Transcribe completed"), t("Transcript saved"));
    } catch (e) {
      notify(t("Couldn't do that"), String(e));
    } finally {
      setTranscribing(false);
    }
  }, [projectId, transcribing]);

  const handleExport = useCallback(async () => {
    if (!projectId || exporting) return;
    try {
      setExporting(true);
      const report = await invoke<ExportReport>("editor_export", { project_id: projectId, preset_id: exportPreset });
      setExportDone(true);
      setExportOutput(report?.output_path ?? null);
      notify(t("Export completed"), report?.ok ? t("Export saved") : t("Export failed"));
    } catch (e) {
      notify(t("Couldn't do that"), String(e));
    } finally {
      setExporting(false);
    }
  }, [projectId, exporting, exportPreset]);

  return (
    <main className="cp-main cp-editor">
      <div className="cp-col cp-page">
        <div className="cp-page-head">
          <Button size="sm" variant="ghost" onClick={handleBack}>
            {t("Back")}
          </Button>
          <div className="cp-editor-head-info">
            <b>{project?.title ?? t("Editor")}</b>
            <span className="cp-editor-id">{projectId}</span>
          </div>
        </div>
        <div className="cp-editor-body">
          {loading ? (
            <div className="cp-pane cp-rec-hero">
              <h2>{t("Loading project…")}</h2>
              <p>{t("Opening project {projectId}…", { projectId })}</p>
            </div>
          ) : error ? (
            <div className="cp-pane cp-rec-hero">
              <h2>{t("Couldn't load project")}</h2>
              <p>{error}</p>
              <Button variant="secondary" onClick={handleBack}>{t("Back to Library")}</Button>
            </div>
          ) : project ? (
            <div className="cp-editor-view">
              <VideoPreview project={project} meta={meta} />
              <TimelineView project={project} />
              <AnnotationsPanel project={project} />
              <CursorOverlay project={project} />
              <div className="cp-editor-actions">
                <Button
                  size="sm"
                  onClick={handleTranscribe}
                  loading={transcribing}
                  disabled={transcribing || !projectId}
                >
                  {transcribing ? t("Transcribing…") : transcribeDone ? t("Transcribe again") : t("Transcribe project")}
                </Button>
                {transcribeDone && (
                  <span className="cp-editor-transcribe-status">{t("SRT")} · {t("VTT")}</span>
                )}
                <Select
                  size="sm"
                  value={exportPreset}
                  onChange={(value) => setExportPreset(value)}
                  options={EXPORT_PRESETS}
                  placeholder={t("Choose export preset…")}
                  disabled={exporting || !projectId || !project}
                />
                <Button
                  size="sm"
                  onClick={handleExport}
                  loading={exporting}
                  disabled={exporting || !projectId || !project}
                >
                  {exporting ? t("Exporting…") : exportDone ? t("Export again") : t("Export project")}
                </Button>
                {exportDone && (
                  <span className="cp-editor-export-status">{t("MP4")}</span>
                )}
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => assetId && go("player", { asset: String(assetId) })}
                  disabled={!assetId || !projectId}
                >
                  {t("Open video")}
                </Button>
              </div>
            </div>
          ) : (
            <div className="cp-pane cp-rec-hero">
              <h2>{t("No project selected")}</h2>
              <p>{t("Select a project from Library")}</p>
              <Button onClick={handleBack}>{t("Browse Library")}</Button>
            </div>
          )}
        </div>
      </div>
    </main>
  );
}

type Project = {
  id: string;
  title: string;
  created_at: string;
  updated_at: string;
  source: ProjectSource;
  capture: ProjectCapture;
  files: ProjectFiles;
  timeline: Timeline;
  editor_state: EditorState;
};

type ProjectSource = { kind: string; source_id?: string; source_title?: string; crop?: Rect | null };
type Rect = { x: number; y: number; w: number; h: number };
type ProjectCapture = { fps: number; width: number; height: number; scale_factor: number; captured_system_audio: boolean; captured_microphone: boolean; captured_camera: boolean; tracks_cursor: boolean };
type ProjectFiles = { screen?: string; camera?: string; cursor?: string; annotations?: string; meta?: string };
type Timeline = { duration_ms: number; segments: TimelineSegment[] };
type TimelineSegment = { id: string; start_ms: number; end_ms: number; enabled: boolean };
type EditorState = { version: number; playhead_ms: number; zoom: number; annotations_visible: boolean };

type ProjectMeta = {
  width: number;
  height: number;
  fps: number;
  duration_seconds: number;
  frames_encoded: number;
  frames_dropped: number;
  scale_factor: number;
  camera_offset_ms?: number | null;
  camera_file?: string | null;
  camera_normalized: boolean;
}

// Format seconds as MM:SS helper
function formatSeconds(s: number): string {
  const m = Math.floor(s / 60);
  const r = Math.round(s % 60);
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

function VideoPreview({ project, meta }: { project: Project; meta: ProjectMeta | null }) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [playheadMs, setPlayheadMs] = useState(0);
  const [durationMs, setDurationMs] = useState(project.timeline.duration_ms ?? 10000);

  useEffect(() => {
    if (!videoRef.current) return;
    const video = videoRef.current;
    video.src = `./projects/${project.id}/${project.files.screen ?? "screen.mp4"}`;
    video.onloadedmetadata = () => {
      setDurationMs(Math.max(1, Math.round(video.duration * 1000)));
      video.play().catch(() => undefined);
    };
    video.ontimeupdate = () => {
      setPlayheadMs(Math.round(video.currentTime * 1000));
    };
    return () => {
      video.ontimeupdate = null;
      video.onloadedmetadata = null;
    };
  }, [project.id, project.files.screen]);

  const handleSeek = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      const rect = e.currentTarget.getBoundingClientRect();
      const x = e.clientX - rect.left;
      const pct = Math.max(0, Math.min(1, x / rect.width));
      if (videoRef.current && durationMs > 0) {
        videoRef.current.currentTime = pct * (durationMs / 1000);
        setPlayheadMs(pct * durationMs);
      }
    },
    [durationMs],
  );

  return (
    <div className="cp-editor-video">
      <video ref={videoRef} autoPlay playsInline />
      <div className="cp-editor-seekline" onClick={handleSeek}>
        <div className="cp-editor-seekbar" style={{ left: `${(playheadMs / durationMs) * 100}%` }} />
      </div>
      <div className="cp-editor-time">{`${formatSeconds(playheadMs / 1000)} / ${formatSeconds(durationMs / 1000)}`}</div>
    </div>
  );
}

function TimelineView({ project }: { project: Project }) {
  const segments = project.timeline.segments ?? [];
  const [scrub, setScrub] = useState(0);

  return (
    <div className="cp-editor-timeline">
      <div className="cp-editor-timeline-label">{t("Timeline")}</div>
      <div className="cp-editor-timeline-ruler">
        {Array.from({ length: 10 }).map((_, i) => (
          <div key={i} className="cp-editor-tick">
            {formatSeconds(((i / 9) * project.timeline.duration_ms) / 1000)}
          </div>
        ))}
      </div>
      <div className="cp-editor-timeline-segments" onClick={(e) => {
        const rect = e.currentTarget.getBoundingClientRect();
        const x = e.clientX - rect.left;
        const pct = Math.max(0, Math.min(1, x / rect.width));
        setScrub(pct * project.timeline.duration_ms);
      }}>
        {segments.map((seg) => (
          <div
            key={seg.id}
            className={`cp-editor-segment ${seg.enabled ? "cp-editor-segment-enabled" : "cp-editor-segment-disabled"}`}
            style={{
              left: `${(seg.start_ms / project.timeline.duration_ms) * 100}%`,
              width: `${((seg.end_ms - seg.start_ms) / project.timeline.duration_ms) * 100}%`,
            }}
          >
            {seg.id}
          </div>
        ))}
        <div className="cp-editor-scrub-indicator" style={{ left: `${(scrub / project.timeline.duration_ms) * 100}%` }} />
      </div>
      <div className="cp-editor-playhead" style={{ left: `${(scrub / project.timeline.duration_ms) * 100}%` }} />
    </div>
  );
}

function AnnotationsPanel({ project }: { project: Project }) {
  const annotations: any[] = [];
  return (
    <div className="cp-editor-annotations">
      <div className="cp-editor-annotations-head">
        <b>{t("Annotations")}</b>
      </div>
      {annotations.length > 0 ? (
        annotations.map((ann) => (
          <div key={ann.id} className="cp-editor-annotation">
            <span className="cp-editor-ann-kind">{ann.kind ?? ""}</span>
            <span className="cp-editor-ann-range">{formatSeconds(ann.start_ms / 1000)} – {formatSeconds(ann.end_ms / 1000)}</span>
            <span className="cp-editor-ann-text">{ann.text ?? ""}</span>
          </div>
        ))
      ) : (
        <span className="cp-editor-ann-empty">{t("No annotations")}</span>
      )}
    </div>
  );
}

function CursorOverlay({ project }: { project: Project }) {
  const [showCursor, setShowCursor] = useState(true);
  return (
    <div className="cp-editor-cursor-overlay">
      <label className="cp-editor-cursor-toggle">
        <input type="checkbox" checked={showCursor} onChange={(e) => setShowCursor(e.target.checked)} />
        {t("Cursor overlay")}
      </label>
      {showCursor && <span className="cp-editor-cursor-points">{t("Point data available")}</span>}
    </div>
  );
}

// Helper: format seconds as MM:SS
function formatSecondsFn(s: number): string {
  const m = Math.floor(s / 60);
  const r = Math.round(s % 60);
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

type ExportReport = {
  ok: boolean;
  document_rev: string;
  output_path: string;
  duration_ms: number;
  renderer: { requested: string; effective: string; backend: string; parity_grade: string };
  encoder: { requested: string; effective: string; hw_accel: string };
  layout: { template: string; canvas: { w: number; h: number }; aspect: string };
  annotations: { total: number; rendered: number; skipped: number; format?: string };
  captions: { total: number; rendered: number; skipped: number };
  metadata: { written: string[] };
  thumbnail?: { path?: string; at_ms: number };
  cursor?: { samples: number; frames: number; pulses: number; sprite_pack: string; size_px: number };
  zoom?: { mode: string; keyframes: number; segments: number; static_view: boolean };
  fallbacks: { layer: string; requested: string; effective: string; reason: string }[];
  warnings: string[];
  command: string[];
};

const EXPORT_PRESETS: SelectOption[] = [
  { value: "mp4-1080p30-balanced", label: "MP4 1080p30 balanced", description: "1920×1080 @ 30 fps, balanced quality" },
  { value: "mp4-1080p60-high", label: "MP4 1080p60 high", description: "1920×1080 @ 60 fps, high quality" },
  { value: "mp4-720p30-draft", label: "MP4 720p30 draft", description: "1280×720 @ 30 fps, draft quality" },
  { value: "mp4-vertical-1080x1920", label: "MP4 vertical 1080x1920", description: "1080×1920 @ 30 fps, 9:16 aspect" },
  { value: "mp4-square-1080", label: "MP4 square 1080", description: "1080×1080 @ 30 fps, 1:1 aspect" },
  { value: "source-match-archive", label: "Source match archive", description: "Source resolution/FPS, archive quality" },
];

declare global {
  function invoke<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T>;
}