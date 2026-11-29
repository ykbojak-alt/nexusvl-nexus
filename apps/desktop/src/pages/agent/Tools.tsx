// 「AI 可以用的功能」：后端的真实工具列表（启动快照 tools），每个可以单独关掉（设置 toolsOff）。
// 「高级模式」（设置 adv）：打开前要确认一次，勾上「我知道……」才能开；关掉直接关。
// 开关和勾选框是 affectUI 的，自带的过渡曲线在 theme.css 里统一换成了课程的 ease-out-quint；这里不另加动效。
import { Edit02Icon, Layers01Icon, Settings02Icon, TerminalIcon } from "@hugeicons/core-free-icons";
import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog } from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { N_, t, type Key } from "@/i18n";
import { useApp } from "@/lib/store";
import { Icon, type HugeIcon } from "@/parts";
import { setAdv, setToolOn } from "./act";
import { normTool, toolLabel } from "./model";

export function Tools() {
  const tools = useApp((s) => s.tools);
  const offList = useApp((s) => s.settings?.toolsOff);
  const on = useApp((s) => s.settings?.mcpOn ?? true);
  const off = useMemo(() => new Set((offList ?? []).map(normTool)), [offList]);
  if (!tools.length) return null;
  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("Features AI can use")}</h2>
        <p>{on ? t("AI can't use features you turn off") : t("Access is off. These settings take effect once you turn it on above")}</p>
      </div>
      <div className="cp-pane cp-tools">
        {tools.map((tool) => (
          <div className="cp-tool" key={tool.name}>
            {/* 名字是后端给的中文原文（agent.rs 的 label），按界面语言显示 */}
            <Switch
              placement="end"
              label={toolLabel(tool.label)}
              description={<span className="mono">{tool.name}</span>}
              checked={!off.has(normTool(tool.name))}
              onChange={(e) => setToolOn(tool.name, e.target.checked)}
            />
          </div>
        ))}
      </div>
    </section>
  );
}

const UNLOCK: [HugeIcon, Key][] = [
  [TerminalIcon, N_("Choose conversion quality and codecs (ffmpeg options)")],
  [Layers01Icon, N_("Adjust download methods and thread counts (aria2, yt-dlp options)")],
  [Settings02Icon, N_("Handle trickier sites, like ones that need sign-in")],
  [Edit02Icon, N_("Overwrite existing files when a file name is given")],
];

export function Advanced() {
  const adv = useApp((s) => s.settings?.adv ?? false);
  const [ask, setAsk] = useState(false);
  const [ack, setAck] = useState(false);
  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("Advanced mode")}</h2>
      </div>
      <div className="cp-pane cp-group cp-adv" data-on={adv || undefined}>
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("Let AI fine-tune the details")}
            description={adv ? t("On. Everything AI does is recorded in “Recent calls”") : t("Normal mode: AI can only use safe defaults and won't delete or overwrite files by mistake")}
            checked={adv}
            onChange={(e) => {
              if (e.target.checked) {
                setAck(false);
                setAsk(true);
              } else setAdv(false);
            }}
          />
        </div>
        <ul className="cp-unlock" aria-label={t("In Advanced mode, AI can also")}>
          {UNLOCK.map(([icon, text]) => (
            <li key={text}>
              <Icon icon={icon} size={15} />
              <span>{t(text)}</span>
            </li>
          ))}
        </ul>
      </div>
      <Dialog
        className="cp"
        size="sm"
        open={ask}
        onOpenChange={setAsk}
        title={t("Turn on Advanced mode?")}
        description={t("AI can pass options directly to yt-dlp, aria2 and ffmpeg, and can overwrite existing files when it gives a full file name (the original file itself is never overwritten). Everything it does is recorded. Only turn this on if you trust this AI.")}
        closeLabel={t("Close")}
        footer={
          <>
            <Button variant="secondary" className="cp-pill" onClick={() => setAsk(false)}>
              {t("Not now")}
            </Button>
            <Button
              className="cp-pill"
              disabled={!ack}
              onClick={() => {
                setAdv(true);
                setAsk(false);
              }}
            >
              {t("Turn on Advanced mode")}
            </Button>
          </>
        }
      >
        <Checkbox label={t("I understand that AI actions run directly on this computer")} checked={ack} onChange={(e) => setAck(e.target.checked)} />
      </Dialog>
    </section>
  );
}
