import { t } from "@/i18n";
import type { CaptionStyle } from "../tracks";

// W-073-P7d: Concat media-bin Text tab (spec 08-media-bin.md §3) — the
// Styles shelf: named textClipStyles from the layers doc, click adds a
// styled text clip at the playhead. "Default" = no style override.

function StyleSwatch({ style, name }: { style: CaptionStyle | null; name: string }) {
  const s = style;
  return (
    <span className="cx-textstyle-swatch" aria-hidden="true">
      <span
        style={{
          fontSize: s ? Math.max(10, Math.min(22, s.fontSizePx / 3)) : 14,
          color: s?.color ?? "var(--cx-fg)",
          fontWeight: s?.bold ? 700 : 400,
          fontStyle: s?.italic ? "italic" : "normal",
          textShadow: s ? `0 0 ${s.outlinePx}px ${s.outlineColor}, 0 ${s.shadowPx}px ${s.shadowPx}px rgba(0,0,0,.6)` : undefined,
          fontFamily: s?.fontFamily ?? undefined,
        }}
      >
        Ag
      </span>
      <span className="cx-textstyle-name">{name}</span>
    </span>
  );
}

export function TextPane({
  styles,
  onAddText,
  busy,
}: {
  /** Named caption/text styles from the layers doc (textClipStyles). */
  styles?: Record<string, CaptionStyle>;
  /** Add a text clip at the playhead with the picked style (null = default). */
  onAddText?: (style: string | null) => void;
  busy?: boolean;
}) {
  const names = Object.keys(styles ?? {}).sort();
  const disabled = busy || !onAddText;
  return (
    <div className="cx-media-body">
      <div className="cx-media-main">
        <div className="cx-media-bar">
          <span className="cx-media-hint">{t("Text styles")}</span>
        </div>
        <div className="cx-media-grid" role="list">
          <button
            type="button"
            role="listitem"
            className="cx-mediacard cx-textstyle-card"
            disabled={disabled}
            onClick={() => onAddText?.(null)}
            title={t("Add a text clip with the default style")}
          >
            <StyleSwatch style={null} name={t("Default")} />
          </button>
          {names.map((name) => {
            const st = styles![name];
            return (
              <button
                key={name}
                type="button"
                role="listitem"
                className="cx-mediacard cx-textstyle-card"
                disabled={disabled}
                onClick={() => onAddText?.(name)}
                title={t("Add a text clip with the “{name}” style", { name })}
              >
                <StyleSwatch style={st} name={name} />
                <span className="cx-mediacard-meta">
                  {st ? `${st.fontSizePx}px · ${st.color}` : ""}
                </span>
              </button>
            );
          })}
          {names.length === 0 && (
            <div className="cx-media-empty">
              {t("No text styles yet — styles appear here once captions or titles use them.")}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
