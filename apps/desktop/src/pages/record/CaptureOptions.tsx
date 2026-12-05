import { Camera01Icon, CropIcon, Mic01Icon } from "@hugeicons/core-free-icons";
import { t } from "@/i18n";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Icon } from "@/parts";
import type { CaptureConfig, CaptureKind } from "../record/types";

/// The capture-options card: what the recorder will pick up. Edits a CaptureConfig that the
/// page turns into RecordingSpec on Start. "Custom area" hands control to the area picker.
export function CaptureOptions({
  config,
  onChange,
  onPickArea,
  areaLabel,
}: {
  config: CaptureConfig;
  onChange: (patch: Partial<CaptureConfig>) => void;
  onPickArea: () => void;
  areaLabel: string | null;
}) {
  const displays = [
    { value: "primary", label: t("Primary display") },
    { value: "secondary", label: t("Second display") },
  ];

  return (
    <div className="cp-pane cp-rec-opts">
      <div className="cp-rec-opt">
        <div className="lab">
          <b>{t("Capture")}</b>
          <span>{t("What NexusVL records")}</span>
        </div>
        <div className="ctl">
          <SegmentedControl<CaptureKind>
            size="sm"
            value={config.kind}
            onChange={(v) => {
              if (v === "area" && !config.area) onPickArea();
              else onChange({ kind: v });
            }}
            options={[
              { value: "full", label: t("Full display") },
              { value: "window", label: t("Window") },
              { value: "area", label: t("Custom area") },
            ]}
          />
        </div>
      </div>

      {config.kind === "area" && (
        <div className="cp-rec-opt">
          <div className="lab">
            <b>{t("Area")}</b>
            <span>{areaLabel ?? t("No area picked yet")}</span>
          </div>
          <div className="ctl">
            <button type="button" className="cp-rec-ctl" onClick={onPickArea}>
              <Icon icon={CropIcon} size={15} /> {t("Pick area…")}
            </button>
          </div>
        </div>
      )}

      <div className="cp-rec-opt">
        <div className="lab">
          <b>{t("Display")}</b>
          <span>{config.kind === "area" ? t("Custom area, cropped from the display") : t("What NexusVL records")}</span>
        </div>
        <div className="ctl">
          <Select
            size="sm"
            value={config.display ?? "primary"}
            onChange={(v) => onChange({ display: v === "primary" ? null : v })}
            options={displays}
            aria-label={t("Display")}
          />
        </div>
      </div>

      <div className="cp-rec-opt">
        <div className="lab">
          <b>{t("Microphone")}</b>
          <span>{t("Record system audio and your voice")}</span>
        </div>
        <div className="ctl">
          <Icon icon={Mic01Icon} size={16} stroke={1.6} />
          <Switch
            size="sm"
            checked={config.audio}
            onChange={(e) => onChange({ audio: e.target.checked })}
            aria-label={t("Microphone")}
          />
        </div>
      </div>

      <div className="cp-rec-opt">
        <div className="lab">
          <b>{t("Camera")}</b>
          <span>{t("Overlay a camera preview in the corner")}</span>
        </div>
        <div className="ctl">
          <Icon icon={Camera01Icon} size={16} stroke={1.6} />
          <Switch
            size="sm"
            checked={config.faceCam}
            onChange={(e) => onChange({ faceCam: e.target.checked })}
            aria-label={t("Camera")}
          />
        </div>
      </div>

      <div className="cp-rec-opt">
        <div className="lab">
          <b>{t("Frame rate")}</b>
          <span>{t("Smoother video, larger file")}</span>
        </div>
        <div className="ctl">
          <SegmentedControl<string>
            size="sm"
            value={String(config.fps)}
            onChange={(v) => onChange({ fps: Number(v) })}
            options={[
              { value: "24", label: "24" },
              { value: "30", label: "30" },
              { value: "60", label: "60" },
            ]}
          />
        </div>
      </div>

      <div className="cp-rec-opt">
        <div className="lab">
          <b>{t("Replay buffer")}</b>
          <span>{t("Keep the last few minutes so you can save a replay without stopping")}</span>
        </div>
        <div className="ctl">
          <Select
            size="sm"
            value={String(config.replayBufferSeconds ?? 0)}
            onChange={(v) => onChange({ replayBufferSeconds: Number(v) })}
            options={replayBufferOptions()}
            aria-label={t("Replay buffer")}
          />
        </div>
      </div>
    </div>
  );
}

// Replay-buffer length presets (seconds). 0 = off. The backend caps at 3600.
function replayBufferOptions() {
  return [
    { value: "0", label: t("Off") },
    { value: "30", label: t("30 seconds") },
    { value: "60", label: t("1 minute") },
    { value: "300", label: t("5 minutes") },
  ];
}
