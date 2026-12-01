import { t } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Icon } from "@/parts";
import {
  AlertCircleIcon,
  ArrowRight02Icon,
  Cancel01Icon,
  CheckmarkCircle02Icon,
  Clock01Icon,
  LockIcon,
  RefreshIcon,
  Settings02Icon,
} from "@hugeicons/core-free-icons";
import type { RecorderPermissionSnapshot } from "@/lib/types";

const kindLabels: Record<string, string> = {
  screenCapture: t("Screen capture"),
  microphone: t("Microphone"),
  camera: t("Camera"),
  sourcePickerConsent: t("Source picker consent"),
};

const stateLabels: Record<string, string> = {
  granted: t("Permission: Granted"),
  denied: t("Permission: Denied"),
  not_determined: t("Permission: Not determined"),
  restricted: t("Permission: Restricted"),
  not_applicable: t("Permission: Not applicable"),
  unknown: t("Permission: Unknown"),
};

const recoveryLabel = (action: string): string => {
  switch (action) {
    case "request_permission": return t("Request permission");
    case "open_settings": return t("Open settings");
    case "relaunch": return t("Relaunch");
    case "reselect_source": return t("Reselect source");
    default: return "";
  }
};

const stateColor = (state: string) => {
  switch (state) {
    case "granted": return "var(--ok)";
    case "denied": return "var(--err)";
    case "restricted": return "var(--warn)";
    case "not_determined": return "var(--accent)";
    case "not_applicable": return "var(--ink-3)";
    case "unknown": return "var(--ink-3)";
  }
};

const stateIcon = (state: string) => {
  switch (state) {
    case "granted": return <Icon icon={CheckmarkCircle02Icon} size={14} stroke={2} />;
    case "denied": return <Icon icon={Cancel01Icon} size={14} stroke={2} />;
    case "not_determined": return <Icon icon={Clock01Icon} size={14} stroke={2} />;
    case "restricted": return <Icon icon={LockIcon} size={14} stroke={2} />;
    case "not_applicable": return <span style={{ opacity: 0.5 }}>—</span>;
    case "unknown": return <Icon icon={AlertCircleIcon} size={14} stroke={2} />;
  }
};

const recoveryIcon = (action: string) => {
  switch (action) {
    case "request_permission": return <Icon icon={Clock01Icon} size={14} stroke={2} />;
    case "open_settings": return <Icon icon={Settings02Icon} size={14} stroke={2} />;
    case "relaunch": return <Icon icon={ArrowRight02Icon} size={14} stroke={2} />;
    case "reselect_source": return <Icon icon={RefreshIcon} size={14} stroke={2} />;
    default: return <Icon icon={Settings02Icon} size={14} stroke={2} />;
  }
};

export function PermissionPanel({
  snapshot,
  onRequest,
  onOpenSettings,
  onRelaunch,
}: {
  snapshot: RecorderPermissionSnapshot;
  onRequest: (kind: string) => void;
  onOpenSettings: (kind: string) => void;
  onRelaunch: () => void;
}) {
  const kinds: string[] = ["screenCapture", "microphone", "camera", "sourcePickerConsent"];

  return (
    <div className="cp-pane cp-rec-perms">
      <div className="head">
        <b>{t("Permissions")}</b>
      </div>
      {kinds.map((kind) => {
        const item: any = snapshot[kind as keyof typeof snapshot];
        if (!item || (!item.required && item.state === "not_applicable")) return null;
        return (
          <div key={kind} className="cp-rec-perm-row">
            <div className="cp-rec-perm-info">
              <span className="cp-rec-perm-icon" style={{ color: stateColor(item.state) }}>
                {stateIcon(item.state)}
              </span>
              <div className="cp-rec-perm-meta">
                <b>{kindLabels[kind]}</b>
                <span className="cp-rec-perm-state" style={{ color: stateColor(item.state) }}>
                  {stateLabels[item.state]}
                </span>
              </div>
            </div>
            <div className="cp-rec-perm-actions">
              {item.canRequest && (
                <Button size="sm" variant="secondary" onClick={() => onRequest(kind)}>
                  <span>{recoveryIcon("request_permission")}</span> {recoveryLabel("request_permission")}
                </Button>
              )}
              {item.canOpenSettings && (
                <Button size="sm" variant="secondary" onClick={() => onOpenSettings(kind)}>
                  <span>{recoveryIcon("open_settings")}</span> {recoveryLabel("open_settings")}
                </Button>
              )}
              {item.needsRestartAfterGrant && (
                <Button size="sm" variant="secondary" onClick={onRelaunch}>
                  <span>{recoveryIcon("relaunch")}</span> {recoveryLabel("relaunch")}
                </Button>
              )}
            </div>
          </div>
        );
      })}
      {snapshot.hasPermission === false && snapshot.screenCapture.state === "denied" && (
        <div className="cp-rec-perm-banner">
          <span aria-hidden="true" data-testid="alert-icon" style={{ color: "var(--err)" }} />
          <span>{t("Screen capture permission is required to record")}</span>
          {snapshot.screenCapture.canOpenSettings && (
            <Button size="sm" onClick={() => onOpenSettings("screenCapture")}>
              {t("Open settings")}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}