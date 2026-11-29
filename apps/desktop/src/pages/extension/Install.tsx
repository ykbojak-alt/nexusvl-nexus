// 「安装插件」：插件还没上架商店，要「加载已解压的扩展程序」。四步，第一步打开所选浏览器的扩展程序页（extension_install_help），
// 第三步给出插件文件夹（extension_path），能复制、能在访达里显示。选的浏览器存在设置 browser 里。
// 插件已经连上时，步骤收起来（Collapse），需要时再展开。
import { ArrowDown01Icon, Copy01Icon, Folder01Icon, LinkSquare02Icon } from "@hugeicons/core-free-icons";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { t, tx } from "@/i18n";
import { useApp } from "@/lib/store";
import { REVEAL } from "@/lib/os";
import { Collapse, Icon, TipIcon } from "@/parts";
import { copyWithToast } from "@/shell/actions";
import { chooseBrowser, openExtPage, revealPath } from "./act";
import { browserOf, browserOptions, type ExtStatus } from "./model";

export function Install({ st, path }: { st: ExtStatus | null; path: string | null }) {
  const b = browserOf(useApp((s) => s.settings?.browser) || "chrome");
  const connected = !!st?.connected;
  // 用户自己点过就听用户的；没点过：连上了就收起，没连上就展开
  const [open, setOpen] = useState<boolean | null>(null);
  const shown = open ?? !connected;

  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("Install the extension")}</h2>
        <p>{t("The extension isn't in the store yet. Install it with “Load unpacked”")}</p>
        <span className="end">
          <Select size="sm" aria-label={t("Your browser")} className="cp-brsel" value={b.id} onChange={chooseBrowser} options={browserOptions(st?.host ?? null)} />
        </span>
      </div>
      <div className="cp-pane cp-install">
        {connected && (
          <button className="cp-install-toggle" aria-expanded={shown} onClick={() => setOpen(!shown)}>
            <span>{t("The extension is installed. If you switch browsers or computers, follow these steps again")}</span>
            <span className="r">
              {shown ? t("Hide") : t("Show steps")}
              <Icon icon={ArrowDown01Icon} size={14} className="chev" />
            </span>
          </button>
        )}
        <Collapse open={shown}>
          <ol className="cp-how">
            <li>
              <span className="n num">1</span>
              <div>
                <b>{tx("Open the Extensions page in {name}", { name: b.name })}</b>
                <p>
                  {tx("Type {page} in the address bar, or click the button below", { page: <code className="mono">{b.page}</code> })}
                </p>
                <div className="acts">
                  <Button size="sm" className="cp-pill" icon={<Icon icon={b.help ? LinkSquare02Icon : Copy01Icon} size={14} />} onClick={() => openExtPage(b, path ?? "")}>
                    {b.help ? t("Open the Extensions page in {name}", { name: b.name }) : t("Copy address")}
                  </Button>
                </div>
              </div>
            </li>
            <li>
              <span className="n num">2</span>
              <div>
                <b>{t("Turn on “Developer mode” in the top right")}</b>
                <p>{t("You only need to do this once")}</p>
              </div>
            </li>
            <li>
              <span className="n num">3</span>
              <div>
                <b>{t("Click “Load unpacked” and select this folder")}</b>
                <p>{t("The extension comes with NexusVL, no separate download needed")}</p>
                <div className="cp-path">
                  <span className="mono" title={path || undefined}>
                    {path === null ? "…" : path || t("Couldn't find the extension folder. Try reinstalling NexusVL")}
                  </span>
                  <TipIcon size="sm" icon={Copy01Icon} label={t("Copy location")} disabled={!path} onClick={() => path && copyWithToast(path, t("Copied"), t("Paste this location in “Load unpacked”"))} />
                  <TipIcon size="sm" icon={Folder01Icon} label={t(REVEAL)} disabled={!path} onClick={() => path && revealPath(path)} />
                </div>
              </div>
            </li>
            <li>
              <span className="n num">4</span>
              <div>
                <b>{t("Come back here")}</b>
                <p>{t("While the browser is open, the extension checks in every minute and the status above changes to “Connected”")}</p>
              </div>
            </li>
          </ol>
        </Collapse>
      </div>
    </section>
  );
}
