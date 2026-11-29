// 「允许 AI 助手使用 NexusVL」和连上来的 AI 助手；「连接你的 AI 助手」：Claude Desktop、Cursor 的配置（可以一键写入）、
// Claude Code 的命令、其他 AI 助手用的 Skill。一键写入先给用户看会改哪个文件、合并什么（mcp_config_plan），确认了再写（mcp_config_write）。
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { CodeBlock } from "@/components/ui/code-block";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Switch } from "@/components/ui/switch";
import { N_, t, tx, type Key } from "@/i18n";
import { getPref, setPref } from "@/lib/prefs";
import { useApp } from "@/lib/store";
import { copyWithToast } from "@/shell/actions";
import { exportSkill, mcpCommandOf, setMcpOn } from "./act";
import { useConfigWriter } from "./ConfigWrite";
import { claudeCodeLine, clientName, clientNote, configJson, normTool, shortPath, shq, targetName, toolLabel, type AgentInfo, type Client, type Target } from "./model";

/* ---------------- 允许使用 + 连上来的 AI 助手 ---------------- */

export function Access({ on, clients }: { on: boolean; clients: Client[] | null }) {
  const tools = useApp((s) => s.tools);
  const label = (name: string) => {
    const tool = tools.find((x) => normTool(x.name) === normTool(name));
    return tool ? toolLabel(tool.label) : name;
  };
  return (
    <section className="cp-sec">
      <div className="cp-pane cp-group">
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("Let AI assistants use NexusVL§legacy-2969aafd")}
            description={t("Claude, Cursor and others can download, convert and find items for you, only on this computer")}
            checked={on}
            onChange={(e) => setMcpOn(e.target.checked)}
          />
        </div>
        {(clients ?? []).map((c) => (
          <div className="cp-set-row cp-client" key={c.name}>
            <div className="who">
              <span className="cp-live" data-off={!(on && c.connected) || undefined} />
              <div>
                <b>
                  {clientName(c.name)}
                  <span className={`st${on && c.connected ? " on" : ""}`}>{c.connected ? (on ? t("Connected§legacy-365d1b9d") : t("Connected, but can't use NexusVL right now")) : t("Not connected§legacy-057a6110")}</span>
                </b>
                <small>{clientNote(c, label)}</small>
              </div>
            </div>
          </div>
        ))}
      </div>
      {clients && !clients.length && <p className="cp-sec-note">{t("No AI assistant has connected yet. Once you connect one with the steps below, it shows up here.")}</p>}
    </section>
  );
}

/* ---------------- 连接你的 AI 助手 ---------------- */

const HINT: Record<"claude" | "cursor", Key> = {
  claude: N_("Merge it in from “Settings › Developer › Edit Config” in Claude Desktop, or click “Add automatically”. Restart Claude Desktop afterwards."),
  cursor: N_("You can also add it in “Settings › MCP” in Cursor, or click “Add automatically”. Restart Cursor afterwards."),
};

const TARGETS: Target[] = ["claude", "cursor", "code", "skill"];

export function Connect({ info }: { info: AgentInfo | null }) {
  const [target, setTarget] = useState<Target>(() => {
    const v = getPref<string>("agentTarget", "claude");
    return (TARGETS as string[]).includes(v) ? (v as Target) : "claude";
  });
  // 一键写入（先给用户看会改什么，确认了再写）：和上手引导共用
  const writer = useConfigWriter(info);
  const cmd = mcpCommandOf(info);
  const name = targetName(target);

  const pick = (v: Target) => {
    setTarget(v);
    setPref("agentTarget", v);
  };

  let body;
  if (target === "claude" || target === "cursor") {
    const path = info?.configs?.[target];
    body = (
      <>
        <CodeBlock language="json" filename={path ? shortPath(path, info) : name} code={configJson(cmd)} copyable={false} />
        <div className="cp-connect-foot">
          <p>{t(HINT[target])}</p>
          <div className="acts">
            <Button variant="secondary" size="sm" className="cp-pill" onClick={() => copyWithToast(configJson(cmd), t("Copied"), t("Paste it into the {name} config file", { name }))}>
              {t("Copy")}
            </Button>
            <Button size="sm" className="cp-pill" loading={writer.busy} onClick={() => writer.start(target)}>
              {t("Add automatically")}
            </Button>
          </div>
        </div>
      </>
    );
  } else if (target === "code") {
    body = (
      <>
        <CodeBlock language="bash" filename={t("Terminal")} code={claudeCodeLine(cmd)} copyable={false} />
        <div className="cp-connect-foot">
          <p>{t("Run this line in Terminal. New Claude Code sessions can then use NexusVL.")}</p>
          <div className="acts">
            <Button variant="secondary" size="sm" className="cp-pill" onClick={() => copyWithToast(claudeCodeLine(cmd), t("Copied"), t("Paste it into Terminal and run it"))}>
              {t("Copy")}
            </Button>
          </div>
        </div>
      </>
    );
  } else {
    body = (
      <>
        {/* SKILL.md 的内容后端给（只有英文一种），不翻 */}
        <CodeBlock language="markdown" filename="nexusvl/SKILL.md" code={info?.skill || t("Loading Skill…")} wrap maxHeight={260} copyable={false} />
        <div className="cp-connect-foot">
          <p>{tx("For AI assistants that support Skills: export it and put it in their skills folder. They also need to connect over MCP, with the command {cmd}.", { cmd: <code className="mono">{shq(cmd)} mcp --stdio</code> })}</p>
          <div className="acts">
            <Button variant="secondary" size="sm" className="cp-pill" disabled={!info?.skill} onClick={() => copyWithToast(info?.skill ?? "", t("Copied"), t("Paste it into the AI assistant's Skills or custom instructions"))}>
              {t("Copy")}
            </Button>
            <Button size="sm" className="cp-pill" onClick={() => exportSkill(info)}>
              {t("Export Skill file")}
            </Button>
          </div>
        </div>
      </>
    );
  }

  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("Connect your AI assistant")}</h2>
        <p>{t("Not sure where to paste it? Look for “MCP” or “Tools” in your AI assistant's settings")}</p>
      </div>
      <div className="cp-pane cp-connect">
        <SegmentedControl aria-label={t("AI assistant")} size="sm" value={target} onChange={(v) => pick(v as Target)} options={TARGETS.map((x) => ({ value: x, label: targetName(x) }))} />
        {/* 换客户端：高频的切换，内容直接换，不做动画（配方 1.10） */}
        <div className="cp-connect-body">{body}</div>
      </div>

      {writer.dialog}
    </section>
  );
}
