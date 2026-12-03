import { Download01Icon, FolderImportIcon, RecordIcon, SparklesIcon } from "@hugeicons/core-free-icons";
import { t } from "@/i18n";
import { Badge, type BadgeTone } from "@/components/ui/badge";
import { Icon } from "@/parts";
import { assetSource, type Asset, type AssetSource } from "./model";

// The library is one store for downloads, recordings, disk imports and
// generated derivatives — this pill makes the origin visible at a glance.
const SOURCE: Record<AssetSource, { icon: typeof RecordIcon; tone: BadgeTone; label: Parameters<typeof t>[0] }> = {
  downloaded: { icon: Download01Icon, tone: "info", label: "Downloaded" },
  recorded: { icon: RecordIcon, tone: "danger", label: "Recorded" },
  generated: { icon: SparklesIcon, tone: "purple", label: "Generated" },
  imported: { icon: FolderImportIcon, tone: "neutral", label: "Imported" },
};

export function SourceBadge({ a, size = "sm" }: { a: Asset; size?: "sm" | "md" }) {
  const src = assetSource(a);
  const s = SOURCE[src];
  return (
    <Badge size={size} tone={s.tone} className="lib-src-badge" icon={<Icon icon={s.icon} size={11} />}>
      {t(s.label)}
    </Badge>
  );
}
