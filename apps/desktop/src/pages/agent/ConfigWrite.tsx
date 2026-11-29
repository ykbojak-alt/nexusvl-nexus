// 一键写入 AI 助手的配置：先 mcp_config_plan 给用户看会改哪个文件、合并什么，确认了再 mcp_config_write。
// 「AI 助手」页的「连接你的 AI 助手」和上手引导最后一页共用（样式 .cp-plan 在 agent.css，AI 助手页已经加载）。
import { useRef, useState, type ReactNode } from "react";
import { AlertDialog } from "@/components/ui/dialog";
import { CodeBlock } from "@/components/ui/code-block";
import { joinList, t } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { useDelayed } from "@/lib/hooks";
import { notify } from "@/lib/notify";
import { shortPath, targetName, tidyJson, type AgentInfo, type ConfigPlan, type ConfigWritten } from "./model";

export type WriteClient = "claude" | "cursor";

/** start(client) 开始；busy 是「正在看要改什么」超过 300ms（不到 300ms 的不转圈，配方 1.10）；dialog 放进页面里。
 *  onWritten：真的写进去了（或者本来就一模一样）以后调用 */
export function useConfigWriter(info: AgentInfo | null, onWritten?: (client: WriteClient) => void): { start: (c: WriteClient) => void; busy: boolean; dialog: ReactNode } {
  const [planning, setPlanning] = useState(false);
  const [plan, setPlan] = useState<{ client: WriteClient; p: ConfigPlan } | null>(null);
  const busy = useDelayed(planning, 300);

  const start = (client: WriteClient) => {
    if (planning) return;
    setPlanning(true);
    invoke<ConfigPlan>("mcp_config_plan", { client })
      .then((p) => {
        if (p.unchanged) {
          notify(t("{name} is already connected", { name: targetName(client) }), t("NexusVL is already in the config file, nothing to add"));
          onWritten?.(client);
        } else setPlan({ client, p });
      })
      .catch((e) => notify(t("Couldn't add automatically"), t("{reason}. You can click “Copy” and paste it yourself.", { reason: errText(e) })))
      .finally(() => setPlanning(false));
  };

  // 确认弹窗退场时还要显示原来的内容，不能跟着变空（退场规则 1.4 第 7 条）
  const last = useRef(plan);
  if (plan) last.current = plan;
  const shown = last.current;
  const notes = shown
    ? [
        shown.p.exists ? t("The original file is backed up first as a .bak file with the same name.") : t("This file doesn't exist yet and will be created."),
        shown.p.others.length ? t("{n} other MCP servers in the file ({names}) stay unchanged.", { n: shown.p.others.length, names: joinList(shown.p.others) }) : "",
        shown.p.previous != null ? t("The existing nexusvl entry will be replaced with the snippet above.") : "",
        t("Restart {name} afterwards to start using it.", { name: targetName(shown.client) }),
      ].filter(Boolean)
    : [];

  const dialog = (
    <AlertDialog
      className="cp"
      size="md"
      open={!!plan}
      onOpenChange={(o) => !o && setPlan(null)}
      title={shown ? t("Add to {name} settings?", { name: targetName(shown.client) }) : t("Add to settings?")}
      description={t("NexusVL will merge the snippet below into the config file and leave everything else as it is.")}
      confirmLabel={t("Add")}
      cancelLabel={t("Cancel")}
      onConfirm={() => {
        const s = shown;
        if (!s) return;
        return invoke<ConfigWritten>("mcp_config_write", { client: s.client })
          .then((r) => {
            const n = targetName(s.client);
            if (r.unchanged) notify(t("{name} is already connected", { name: n }), t("NexusVL is already in the config file"));
            else
              notify(
                t("Added to {name} settings", { name: n }),
                r.backup ? t("Restart {name} to apply. The original file is backed up at {path}", { name: n, path: shortPath(r.backup, info) }) : t("Restart {name} to apply", { name: n }),
              );
            onWritten?.(s.client);
          })
          .catch((e) => {
            notify(t("Couldn't add to settings"), errText(e));
            throw e;
          });
      }}
    >
      {shown && (
        <div className="cp-plan">
          <div className="k">{t("This file will change")}</div>
          <div className="v mono" title={shown.p.path}>
            {shortPath(shown.p.path, info)}
          </div>
          <div className="k">{t("What gets merged in")}</div>
          <CodeBlock code={tidyJson(shown.p.snippet)} copyable={false} wrap maxHeight={200} />
          <ul className="cp-plan-notes">
            {notes.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
        </div>
      )}
    </AlertDialog>
  );
  return { start, busy, dialog };
}
