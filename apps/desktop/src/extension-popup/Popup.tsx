// 浏览器插件的工具栏面板（界面规范见 docs/design/README.md）：
// 顶上 logo + 连接状态 + 设置；这个网页的卡片；类型分段；能下载的一条条（清晰度、下载、进度环点一下停止、下载过了）；
// 全部下载；三个开关；底部「打开 NexusVL」。没开、没装、连不上 NexusVL 时，中间换成说明和按钮。
// 这个网页的卡片右边「存下」：存成网页（lib/snapshot.js）、存成 Markdown，交给网页部件做、面板关掉；用不到 NexusVL，没开、没装时也有。
//
// 动效（配方 l4）：面板是浏览器自己画的窗口，打开不加动画；行里的状态直接换，不做布局动画；
// 只有按钮按下（affectUI 自带）、悬停底色（150ms ease）、读到缩略图（150ms 淡入，已经在缓存里的直接显示）。
// 「带上这个网站的登录状态」：按网站记（主域名），默认开；关掉的网站下载、读取信息时不读 cookies（后台 background.js 的「登录状态」一节）。
// 录直播的那一行：不放进度环，写「正在录制 · 已录 12:34」（按秒走，等宽数字，不做动画），底下一行「取消录制」「停止并保存」；
// 取消会删掉录到的，先在这一行里问一句（照桌面端的说法），再点一次「取消录制」才生效。
import {
  AiBrain01Icon,
  AlertCircleIcon,
  ArrowDown01Icon,
  ArrowRight01Icon,
  CheckmarkCircle02Icon,
  Download04Icon,
  FileDownloadIcon,
  Globe02Icon,
  Html5Icon,
  Image01Icon,
  Note01Icon,
  Link01Icon,
  MusicNote01Icon,
  PlayListIcon,
  RefreshIcon,
  Settings02Icon,
  StopIcon,
  Video01Icon,
} from "@hugeicons/core-free-icons";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { Tooltip } from "@/components/ui/tooltip";
import { N_, t, tx } from "@/i18n";
import { host, mb } from "@/lib/format";
import { NexusVLLogo, Elapsed, Icon, type HugeIcon } from "@/parts";
import { closePopup, inExtension, send, tellPage } from "./bridge";
import {
  chosen,
  cleanTitle,
  KIND,
  metaBits,
  options,
  plainSize,
  rowView,
  type Check,
  type Choice,
  type Conn,
  type Dl,
  type Fail,
  type Item,
  type JobLite,
  type Opt,
  type PopupError,
  type Probe,
  type RowView,
  type State,
} from "./model";
import "./popup.css";

type Filter = "all" | Item["kind"];
const HOST_DOWN = /HOST_MISSING|HOST_BROKEN|APP_NOT_RUNNING|HOST_GONE|TIMEOUT/;

/** 电脑是什么系统：去哪里打开 NexusVL、怎么装，说法不一样（macOS「应用程序」，Windows 开始菜单、安装程序，Linux 应用列表、deb / AppImage）。
 *  面板不走桌面端的 lib/bridge（那里带着 Tauri 的接口），这里自己看；演示构建可以用 `&os=win` / `&os=linux` 换 */
const OS = (() => {
  const forced = inExtension ? null : new URLSearchParams(location.search).get("os");
  if (forced === "mac" || forced === "win" || forced === "linux") return forced;
  return /Mac/.test(navigator.platform) ? "mac" : /Win/.test(navigator.platform) ? "win" : "linux";
})();
const WAKE_FAILED = OS === "mac" ? N_("Couldn't open NexusVL. Open it from “Applications”, then click again.") : OS === "win" ? N_("Couldn't open NexusVL. Open it from the Start menu, then click again.") : N_("Couldn't open NexusVL. Open it from your app list, then click again.");
const OPEN_APP = OS === "mac" ? N_("Open NexusVL (in “Applications”).") : OS === "win" ? N_("Open NexusVL (in the Start menu).") : N_("Open NexusVL (in your app list).");
/** 下载安装包的地方（GitHub 上最新的 Release） */
const RELEASES_URL = "https://github.com/ykbojak-alt/nexusvl-nexus/releases/latest";
const INSTALL_APP = OS === "mac" ? N_("Open the NexusVL installer and drag NexusVL to “Applications”.") : OS === "win" ? N_("Run the NexusVL installer.") : N_("Install NexusVL (the .deb package or the AppImage).");

export function Popup() {
  const [st, setSt] = useState<State | null>(null);
  const [fatal, setFatal] = useState("");
  const [dl, setDl] = useState<Record<string, Dl>>({});
  const [jobs, setJobs] = useState<Record<number, JobLite>>({});
  const [checks, setChecks] = useState<Record<string, Check>>({});
  const [qual, setQual] = useState<Record<string, Choice>>({});
  const [rowErr, setRowErr] = useState<Record<string, string>>({});
  const [filter, setFilter] = useState<Filter>("all");
  const [waking, setWaking] = useState<"" | "busy" | "fail">("");
  const [hello, setHello] = useState(false);

  /** 读一次后台的状态：连接、这个页面的条目、进行中的下载、开关 */
  const load = useCallback(async () => {
    const s = await send<State>({ t: "state" });
    setSt(s);
    setDl(s.dl || {});
    setQual(s.qual || {});
    return s;
  }, []);

  useEffect(() => {
    load().catch((e: Error) => setFatal(e.message));
  }, [load]);

  const conn: Conn | null = st?.conn ?? null;
  const items = useMemo(() => st?.items ?? [], [st]);

  // 补信息：整页的问下载引擎（各清晰度多大，几秒），每一条查一下素材库里有没有，图片读一下尺寸
  const asked = useRef(new Set<string>());
  useEffect(() => {
    if (conn !== "ok") return;
    for (const it of items) {
      if (asked.current.has(it.id)) continue;
      asked.current.add(it.id);
      send<Check>({ t: "check", itemId: it.id })
        .then((c) => c.found && setChecks((m) => ({ ...m, [it.id]: c })))
        .catch(() => undefined);
      if (it.src === "page" && !it.probe)
        send<Probe>({ t: "probe", itemId: it.id })
          .then((p) => setSt((s) => s && { ...s, items: s.items.map((x) => (x.id === it.id ? { ...x, probe: p, name: p.title || x.name, img: x.img || p.thumbnail || undefined } : x)) }))
          .catch(() => undefined);
    }
  }, [conn, items]);

  // 进度：有下载在进行就每 800ms 问一次；在 NexusVL 里取消了的任务不再回来，那一行回到可以下载
  const ids = useMemo(() => Object.values(dl).map((d) => d.job).filter((x): x is number => typeof x === "number" && x > 0), [dl]);
  const idKey = ids.join(",");
  useEffect(() => {
    if (conn !== "ok" || !ids.length) return;
    let alive = true;
    const tick = async () => {
      // 这一次问的是哪几个任务：回复回来以前，「全部下载」可能又开始了新的一条（dl 里多了它，ids 里还没有）
      const asked = ids;
      try {
        const list = await send<JobLite[]>({ t: "jobs", ids: asked });
        if (!alive) return;
        setJobs((m) => {
          const next = { ...m };
          for (const j of list) next[j.id] = j;
          return next;
        });
        const live = new Set(list.map((j) => j.id));
        setDl((d) => {
          // 只把这一次问到、回复里却没有的当成「在 NexusVL 里取消了」；没问到的新任务等下一轮
          // （原来按最新的 dl 判断，刚开始的那一条会被误删、悄悄回到「可以下载」：第三轮插件回归 t4 的偶发问题）
          const gone = Object.entries(d).filter(([, v]) => v.job > 0 && asked.includes(v.job) && !live.has(v.job));
          if (!gone.length) return d;
          const n = { ...d };
          for (const [k] of gone) delete n[k];
          return n;
        });
      } catch {
        /* NexusVL 刚关掉：下一次 state 会说清楚 */
      }
    };
    tick();
    const timer = setInterval(tick, 800);
    return () => {
      alive = false;
      clearInterval(timer);
    };
    // ids 用 idKey 比较，避免每次渲染都重新开计时器
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [conn, idKey]);

  /** 和 NexusVL 断开了（中途关掉、卸载）：重新读一次状态，界面换成对应的说明。
   *  NexusVL 还开着、只是这一次没交出去（等太久没回话、连接程序中途断了）：这一行写清楚，不悄悄回到「可以下载」 */
  const failed = useCallback(
    (it: Item | null, e: unknown) => {
      const err = e as PopupError;
      const code = err.code || err.message || "";
      if (HOST_DOWN.test(code)) {
        load().catch(() => undefined);
        if (it && /TIMEOUT|HOST_GONE/.test(code))
          setRowErr((m) => ({ ...m, [it.id]: /TIMEOUT/.test(code) ? t("NexusVL didn't answer. It may have received it, so check the download list in NexusVL first") : t("The connection to NexusVL dropped and it wasn't sent. Click download again") }));
        return;
      }
      if (it) setRowErr((m) => ({ ...m, [it.id]: err.fail?.message || err.message || t("That didn't work") }));
    },
    [load],
  );

  const choiceOf = useCallback(
    (it: Item): Choice => {
      const o = options(it);
      const k = chosen(it, o, qual, st?.settings.qpref);
      return k >= 0 ? o[k].ch : {};
    },
    [qual, st?.settings.qpref],
  );

  const download = useCallback(
    async (it: Item) => {
      const ch = choiceOf(it);
      setRowErr((m) => {
        const n = { ...m };
        delete n[it.id];
        return n;
      });
      setDl((d) => ({ ...d, [it.id]: { job: 0, ch } }));
      try {
        const job = await send<JobLite>({ t: "download", itemId: it.id, ch });
        setDl((d) => ({ ...d, [it.id]: { job: job.id, ch } }));
        setJobs((m) => ({ ...m, [job.id]: job }));
      } catch (e) {
        setDl((d) => {
          const n = { ...d };
          delete n[it.id];
          return n;
        });
        failed(it, e);
      }
    },
    [choiceOf, failed],
  );

  /** 点进度环：停止这个下载，那一行回到可以下载的样子 */
  const stop = useCallback(
    async (it: Item) => {
      const d = dl[it.id];
      setDl((m) => {
        const n = { ...m };
        delete n[it.id];
        return n;
      });
      try {
        await send({ t: "stop", itemId: it.id, job: d?.job || undefined });
      } catch (e) {
        failed(it, e);
      }
    },
    [dl, failed],
  );

  /** 录直播「停止并保存」：录到的部分整理好放进素材库；点了马上显示「正在保存」，不等下一轮 */
  const save = useCallback(
    async (it: Item) => {
      const d = dl[it.id];
      if (!d?.job) return;
      try {
        await send({ t: "save", itemId: it.id, job: d.job });
        setJobs((m) => {
          const j = m[d.job];
          return j?.rec ? { ...m, [d.job]: { ...j, phase: "merge", rec: { ...j.rec, stopping: true, until: Date.now() } } } : m;
        });
      } catch (e) {
        // 刚好直播自己结束了（已经在保存）：下一轮会显示真实的样子
        const pe = e as PopupError;
        if (pe.code !== "NOT_RECORDING" && !/只有正在录制/.test(pe.message || "")) failed(it, e);
      }
    },
    [dl, failed],
  );

  const open = useCallback(
    (target: Record<string, unknown>) => {
      send({ t: "open", target })
        .then(() => closePopup())
        .catch((e) => failed(null, e));
    },
    [failed],
  );

  const pick = useCallback((it: Item, o: Opt) => {
    setQual((m) => ({ ...m, [it.id]: o.ch }));
    send({ t: "qual", itemId: it.id, ch: o.ch }).catch(() => undefined);
  }, []);

  /** 发给 AI：进度在网页角落的卡片里显示，面板可以关掉；网页里没有 NexusVL（浏览器自己的页面）就直接交给 NexusVL */
  const toAI = useCallback((it: Item) => {
    tellPage({ t: "share-item", itemId: it.id, name: it.name, img: it.img, dur: it.dur })
      .catch(() => send({ t: "share", itemId: it.id }))
      .finally(() => closePopup());
  }, []);

  const setOpt = useCallback(
    (k: "inj", v: boolean) => {
      setSt((s) => s && { ...s, settings: { ...s.settings, [k]: v } });
      send({ t: "settings", patch: { [k]: v } }).catch(() => undefined);
    },
    [setSt],
  );

  /** 「带上这个网站的登录状态」：只记这个网站 */
  const setLogin = useCallback((on: boolean) => {
    setSt((s) => (s && s.login ? { ...s, login: { ...s.login, on } } : s));
    send({ t: "login", on }).catch(() => undefined);
  }, []);

  /** 失败了再试一次：先把 NexusVL 里那条失败的去掉（不留两条），再下载（会带上现在的登录状态） */
  const retry = useCallback(
    async (it: Item) => {
      const d = dl[it.id];
      if (d?.job) await send({ t: "stop", itemId: it.id, job: d.job }).catch(() => undefined);
      download(it);
    },
    [dl, download],
  );

  /** 打开 NexusVL：宿主会去启动它；之后每 0.8 秒看一次，最多 10 秒 */
  const wake = useCallback(async () => {
    setWaking("busy");
    await send({ t: "open", target: {} }).catch(() => undefined);
    for (let i = 0; i < 12; i++) {
      const s = await load().catch(() => null);
      if (s?.conn === "ok") {
        setWaking("");
        setHello(true);
        setTimeout(() => setHello(false), 3000);
        return;
      }
      await new Promise((r) => setTimeout(r, 800));
    }
    setWaking("fail");
  }, [load]);

  const views = useMemo(() => {
    const v: Record<string, RowView> = {};
    for (const it of items) v[it.id] = rowView(it, dl, jobs, checks);
    return v;
  }, [items, dl, jobs, checks]);

  if (fatal) return <Shell conn={null} onGear={() => undefined}><EmptyState bare icon={null} title={t("Something went wrong")} text={fatal} /></Shell>;
  if (!st) return <Shell conn={null} onGear={() => undefined} loading />;

  const host_ = host(st.page.url || "");
  const title = cleanTitle(st.page.title) || host_;
  const counts: Record<Filter, number> = { all: items.length, video: 0, audio: 0, image: 0 };
  for (const it of items) counts[it.kind]++;
  const kinds = (["video", "audio", "image"] as const).filter((k) => counts[k]);
  const shown = items.filter((i) => filter === "all" || i.kind === filter);
  const idle = items.filter((i) => views[i.id]?.k === "idle");
  const running = items.filter((i) => views[i.id]?.k === "run").length;
  // 正在录直播、正在保存录到的部分：按钮不说「都在 NexusVL 里了」
  const recs = items.filter((i) => views[i.id]?.k === "rec" || views[i.id]?.k === "saving").length;

  return (
    <Shell conn={st.conn} onGear={() => open({ page: "extension" })} onOpen={() => open({})}>
      {st.conn !== "ok" ? (
        <>
          {/^https?:/.test(st.page.url || "") && <PageCard title={title} sub={host_} canClone={false} />}
          <Offline conn={st.conn} reason={st.reason} waking={waking} onWake={wake} onRetry={() => load().catch(() => undefined)} />
        </>
      ) : (
        <>
          {hello && (
            <div className="xp-hello" role="status">
              <Icon icon={CheckmarkCircle02Icon} size={15} />
              {t("NexusVL is connected. You can download now")}
            </div>
          )}
          {st.stale && (
            <div className="xp-hello xp-stale" role="status">
              <Icon icon={AlertCircleIcon} size={15} />
              <span>{t("The extension is older than NexusVL {version}. Click “Reload” on the Extensions page", { version: st.stale })}</span>
              <button type="button" className="xp-link" onClick={openExtensionsPage}>
                {t("Open")}
              </button>
            </div>
          )}
          <PageCard title={title} sub={`${host_}${items.length ? ` · ${t("{n} found on this page", { n: items.length })}` : ""}`} canClone />
          {items.length ? (
            <>
              {kinds.length > 1 && (
                <div className="xp-seg">
                  <SegmentedControl<Filter>
                    aria-label={t("Filter by type")}
                    size="sm"
                    fullWidth
                    value={filter}
                    onChange={setFilter}
                    options={[{ value: "all", label: t("All"), count: counts.all }, ...kinds.map((k) => ({ value: k as Filter, label: t(KIND[k]), count: counts[k] }))]}
                  />
                </div>
              )}
              <ul className="xp-rows" aria-label={t("Downloadable on this page")}>
                {shown.map((it) => (
                  <Row
                    key={it.id}
                    it={it}
                    view={views[it.id]}
                    err={rowErr[it.id]}
                    loginOff={st.login?.on === false}
                    qual={qual}
                    qpref={st.settings.qpref}
                    onDownload={download}
                    onRetry={retry}
                    onStop={stop}
                    onSave={save}
                    onPick={pick}
                    onAI={toAI}
                    onOpen={open}
                  />
                ))}
              </ul>
              <div className="xp-all">
                <Button
                  className="cp-pill"
                  disabled={!idle.length}
                  icon={idle.length ? <Icon icon={Download04Icon} size={15} /> : running || recs ? <Spinner size={14} /> : <Icon icon={CheckmarkCircle02Icon} size={15} />}
                  onClick={async () => {
                    for (const it of idle) await download(it);
                  }}
                >
                  {idle.length ? t("Download all ({n})", { n: idle.length }) : running ? t("Downloading {n} items…", { n: running }) : recs ? t("Recording live stream…") : t("All in NexusVL")}
                </Button>
              </div>
            </>
          ) : (
            <EmptyState
              className="xp-empty"
              bare
              icon={Video01Icon}
              title={t("No videos or images to download on this page")}
              text={t("On some sites, videos only show up after you click play. If you have a link, you can also give it straight to NexusVL.")}
              action={
                <Button variant="secondary" size="sm" icon={<Icon icon={Link01Icon} size={15} />} onClick={() => open({ paste: true })}>
                  {t("Paste a link to download")}
                </Button>
              }
            />
          )}
          <div className="xp-opts cp-group" role="group" aria-label={t("Extension settings")}>
            <div className="cp-set-sw">
              <Switch size="sm" placement="end" label={t("Show download buttons on web pages")} checked={st.settings.inj} onChange={(e) => setOpt("inj", e.target.checked)} />
            </div>
            {st.login?.site && (
              <div className="cp-set-sw">
                <Switch
                  size="sm"
                  placement="end"
                  label={t("Use my sign-in for this site")}
                  description={t("Lets you download videos that need sign-in")}
                  checked={st.login.on}
                  onChange={(e) => setLogin(e.target.checked)}
                />
              </div>
            )}
          </div>
        </>
      )}
    </Shell>
  );
}

/** 这个网页：标题、网站名，右边「存下」菜单（交给网页部件做，面板关掉，进度在网页右下角的卡片里）。
 *  复刻整站要 NexusVL 开着（录下的文件交给它、打开时由它回放），没开时那一项不能点 */
function PageCard({ title, sub, canClone }: { title: string; sub: string; canClone: boolean }) {
  const run = (cmd: "ctx-page" | "ctx-md" | "ctx-clone") => {
    tellPage({ t: cmd }).catch(() => undefined);
    closePopup();
  };
  // 这台电脑上有 magpie（本机的模型网关）：多一项「用 AI 复刻成可改的工程」，打开插件里的 ai.html
  const [ai, setAi] = useState(false);
  useEffect(() => {
    send({ t: "magpie" }).then(() => setAi(true), () => undefined);
  }, []);
  return (
    <section className="xp-page" aria-label={t("This page")}>
      <div className="xp-page-t">
        <strong title={title}>{title}</strong>
        <span>{sub}</span>
      </div>
      <DropdownMenu
        align="end"
        aria-label={t("Save this page")}
        items={[
          { label: t("Save as web page"), description: t("One .html file that opens even offline"), icon: Html5Icon, onSelect: () => run("ctx-page") },
          { label: t("Save as Markdown"), description: t("Just the text and images"), icon: Note01Icon, onSelect: () => run("ctx-md") },
          {
            label: t("Clone site…"),
            description: canClone ? t("Record every request, replay it here") : t("Needs NexusVL open"),
            icon: Globe02Icon,
            divider: true,
            disabled: !canClone,
            onSelect: () => run("ctx-clone"),
          },
          ...(ai
            ? [
                {
                  label: t("Rebuild with AI…"),
                  description: canClone ? t("Rewrite as HTML / CSS via magpie") : t("Needs NexusVL open"),
                  icon: AiBrain01Icon,
                  disabled: !canClone,
                  onSelect: () => {
                    send({ t: "ai-open" }).catch(() => undefined);
                    closePopup();
                  },
                },
              ]
            : []),
        ]}
        trigger={({ triggerProps }) => (
          <Button size="sm" variant="secondary" icon={<Icon icon={FileDownloadIcon} size={14} />} {...triggerProps}>
            {t("Save")}
          </Button>
        )}
      />
    </section>
  );
}

/** 打开这个浏览器的扩展程序页面、定位到 NexusVL 插件（Edge、Brave 等也认 chrome:// 的写法） */
function openExtensionsPage() {
  if (typeof chrome === "undefined" || !chrome.runtime?.id) return;
  chrome.tabs.create({ url: `chrome://extensions/?id=${chrome.runtime.id}` }).catch(() => undefined);
}

/** 面板外框：顶上 logo + 状态 + 设置，底下「打开 NexusVL」 */
function Shell({ conn, onGear, onOpen, loading, children }: { conn: Conn | null; onGear: () => void; onOpen?: () => void; loading?: boolean; children?: ReactNode }) {
  const label = conn === "ok" ? t("Connected§legacy-55e00037") : conn === "off" ? t("Not open") : conn === "nohost" ? t("Not installed§legacy-c8d3cdc2") : conn === "broken" ? t("Can't connect") : "";
  return (
    <div className="xp" data-conn={conn ?? undefined}>
      <header className="xp-head">
        <NexusVLLogo size={20} />
        <b>NexusVL</b>
        <span className="st">
          {loading ? <Spinner size={12} label={t("Connecting to NexusVL")} /> : conn && <span className="cp-live" data-off={conn !== "ok" || undefined} data-tone={conn === "ok" ? undefined : "warn"} />}
          {label}
          {conn === "ok" && (
            <Tooltip content={t("Open the “Browser extension” page in NexusVL")} side="bottom" align="end">
              <IconButton icon={Settings02Icon} label={t("Extension settings")} title="" size="sm" onClick={onGear} />
            </Tooltip>
          )}
        </span>
      </header>
      {children}
      <footer className="xp-foot">
        <span>{t("Your downloads are all in NexusVL")}</span>
        {onOpen && conn === "ok" && (
          <button type="button" className="xp-link" onClick={onOpen}>
            {t("Open NexusVL")}
            <Icon icon={ArrowRight01Icon} size={13} />
          </button>
        )}
      </footer>
    </div>
  );
}

/** 没开、没装、连不上：说清楚是哪一种，给能做的那一步 */
function Offline({ conn, reason, waking, onWake, onRetry }: { conn: Conn; reason?: string; waking: "" | "busy" | "fail"; onWake: () => void; onRetry: () => void }) {
  if (conn === "off")
    return (
      <EmptyState
        className="xp-off"
        bare
        icon={<NexusVLLogo size={36} />}
        title={t("NexusVL isn't open")}
        text={waking === "fail" ? t(WAKE_FAILED) : t("NexusVL on your computer does the downloading. Open it to get started.")}
        action={
          <Button size="sm" loading={waking === "busy"} onClick={onWake}>
            {waking === "busy" ? t("Opening…") : waking === "fail" ? t("Try again") : t("Open NexusVL")}
          </Button>
        }
      />
    );
  const broken = conn === "broken";
  return (
    <div className="xp-off">
      <EmptyState
        bare
        icon={<NexusVLLogo size={36} />}
        title={broken ? t("Can't connect to NexusVL") : t("NexusVL isn't on this computer yet")}
        text={
          broken
            ? reason === "forbidden"
              ? t("NexusVL didn't recognize this extension (its ID doesn't match).")
              : t("NexusVL's connector couldn't start. It may have been moved or deleted.")
            : t("NexusVL on your computer does the downloading. Install it to get started.")
        }
        action={
          <>
            {!broken && (
              <Button size="sm" variant="secondary" onClick={() => window.open(RELEASES_URL, "_blank", "noopener")}>
                {t("Download NexusVL")}
              </Button>
            )}
            <Button size="sm" variant="secondary" icon={<Icon icon={RefreshIcon} size={14} />} onClick={onRetry}>
              {t("Check again")}
            </Button>
          </>
        }
      />
      <ol className="xp-steps">
        {broken ? (
          <>
            <li>{t(OPEN_APP)}</li>
            <li>{t("Go to the “Browser extension” page in NexusVL and click “Repair”.")}</li>
            <li>{t("Come back here and click “Check again”.")}</li>
          </>
        ) : (
          <>
            <li>{t(INSTALL_APP)}</li>
            <li>{t("Open NexusVL once and it connects to this browser on its own.")}</li>
            <li>{t("Installed but can't connect? Go to the “Browser extension” page in NexusVL and click “Repair”.")}</li>
          </>
        )}
      </ol>
    </div>
  );
}

type RowProps = {
  it: Item;
  view: RowView;
  err?: string;
  /** 这个网站的「带上登录状态」关着：要登录的失败提示去打开它 */
  loginOff?: boolean;
  qual: Record<string, Choice>;
  qpref?: string;
  onDownload: (it: Item) => void;
  onRetry: (it: Item) => void;
  onStop: (it: Item) => void;
  onSave: (it: Item) => void;
  onPick: (it: Item, o: Opt) => void;
  onAI: (it: Item) => void;
  onOpen: (target: Record<string, unknown>) => void;
};

/** 一行：缩略图、名字、小字（类型 · 时长 · 清晰度 · 大小，或者状态），右边一个按钮 */
/** 失败的一句话；要登录、要验证而这个网站的开关关着时，告诉用户去打开它（msg 是 NexusVL 按当时的语言写好的说法） */
function failLine(f: Fail | null | undefined, fallback: string, loginOff?: boolean) {
  const msg = f?.message || fallback;
  return loginOff && (f?.code === "need_login" || f?.code === "need_verify") ? t("{msg} (“Use my sign-in for this site” below is off)", { msg }) : msg;
}

function Row({ it, view, err, loginOff, qual, qpref, onDownload, onRetry, onStop, onSave, onPick, onAI, onOpen }: RowProps) {
  const opts = options(it);
  const k = chosen(it, opts, qual, qpref);
  const cur = k >= 0 ? opts[k] : null;
  const bits = metaBits(it);
  // 「取消录制」点了一次：这一行先问一句，再点一次才取消（录完了、开始保存了就不再问）
  const [asking, setAsking] = useState(false);
  const isRec = view.k === "rec";
  useEffect(() => {
    if (!isRec) setAsking(false);
  }, [isRec]);

  let meta: ReactNode;
  let act: ReactNode;
  switch (view.k) {
    case "rec": {
      const got = view.job.got > 0 ? mb(view.job.got) : "";
      meta = asking ? (
        <span className="bad">
          {got ? t("Cancel this recording? The {size} recorded so far will be deleted. To keep it, click “Stop and save”.", { size: got }) : t("Cancel this recording? What's been recorded will be deleted. To keep it, click “Stop and save”.")}
        </span>
      ) : (
        <span className="num">
          <span className="cp-rec-dot" aria-hidden />
          {tx("Recording · {time} so far", { time: <Elapsed from={view.job.rec!.since} asClock /> })}
          {got && ` · ${got}`}
        </span>
      );
      act = asking ? (
        <>
          <Button variant="ghost" size="sm" onClick={() => setAsking(false)} autoFocus>
            {t("Keep recording")}
          </Button>
          <Button variant="secondary" size="sm" onClick={() => onSave(it)}>
            {t("Stop and save")}
          </Button>
          <Button variant="destructive" size="sm" onClick={() => onStop(it)}>
            {t("Cancel recording")}
          </Button>
        </>
      ) : (
        <>
          <Button variant="ghost" size="sm" onClick={() => setAsking(true)}>
            {t("Cancel recording")}
          </Button>
          <Button size="sm" icon={<Icon icon={StopIcon} size={14} />} onClick={() => onSave(it)}>
            {t("Stop and save")}
          </Button>
        </>
      );
      break;
    }
    case "saving":
      meta = (
        <span className="num">
          {view.job.rec?.interrupted ? t("Finishing the recording from last time") : t("Saving what's been recorded")}
          {view.job.got > 0 ? ` · ${mb(view.job.got)}` : ""}
        </span>
      );
      act = <Spinner size={14} label={t("Saving what's been recorded")} />;
      break;
    case "run":
      meta = <span className="num">{`${t(KIND[it.kind])} · ${view.text}`}</span>;
      act = (
        <Tooltip content={t("Stop download")} side="left">
          <button type="button" className="xp-ring" aria-label={t("{status}, click to stop", { status: view.text })} onClick={() => onStop(it)}>
            <Ring p={view.p} busy={view.busy} />
          </button>
        </Tooltip>
      );
      break;
    case "done":
    case "got":
      meta = (
        <span>
          {bits.join(" · ")} · <span className="ok">{view.k === "done" && view.job.rec ? t("Recorded") : t("Downloaded§legacy-1ff1584a")}</span>
        </span>
      );
      act = (
        <IconButton
          icon={CheckmarkCircle02Icon}
          label={view.k === "done" && view.job.rec ? t("Recorded. Open in NexusVL") : t("Downloaded. Open in NexusVL")}
          size="sm"
          className="xp-got"
          onClick={() => onOpen(view.k === "got" ? { asset: view.check.assetId } : view.job.assetId != null ? { asset: view.job.assetId } : { page: "library" })}
        />
      );
      break;
    case "failed":
      meta = <span className="bad">{failLine(view.job.fail, view.job.err || t("Download failed§legacy-469cd112"), loginOff)}</span>;
      act = <IconButton icon={RefreshIcon} label={t("Try again")} variant="secondary" size="sm" onClick={() => onRetry(it)} />;
      break;
    case "choose":
      meta = <span>{(view.job.entries || []).length ? t("{n} videos, choose in NexusVL", { n: view.job.entries!.length }) : t("Playlist, choose in NexusVL")}</span>;
      act = <IconButton icon={PlayListIcon} label={t("Choose what to download in NexusVL")} variant="secondary" size="sm" onClick={() => onOpen({ page: "downloads", job: view.job.id })} />;
      break;
    default: {
      const size = cur?.size || plainSize(it);
      const chip = opts.length > 1 && !!cur;
      meta = (
        <>
          <span>{bits.join(" · ") + (!chip && size ? " · " + size : "")}</span>
          {chip ? (
            <DropdownMenu
              align="start"
              title={t("Quality§legacy-0e226521")}
              width={200}
              items={opts.map((o, i) => ({ label: o.label, description: [o.size, o.rec ? t("Recommended") : ""].filter(Boolean).join(" · ") || undefined, checked: i === k, onSelect: () => onPick(it, o) }))}
              trigger={({ triggerProps }) => (
                <button type="button" className="xp-q" aria-label={t("Quality for {name}: {quality}", { name: it.name, quality: cur.label })} {...triggerProps}>
                  {cur.label}
                  <Icon icon={ArrowDown01Icon} size={11} />
                </button>
              )}
            />
          ) : null}
          {chip && size && <span className="num">{size}</span>}
        </>
      );
      if (err) meta = <span className="bad">{err}</span>;
      act = (
        <>
          {it.kind === "video" && (
            <Tooltip content={t("Send to AI")} side="left">
              <IconButton icon={AiBrain01Icon} label={t("Send “{name}” to AI", { name: it.name })} title="" size="sm" className="xp-ai" onClick={() => onAI(it)} />
            </Tooltip>
          )}
          <Tooltip content={t("Download")} side="left">
            <IconButton icon={Download04Icon} label={t("Download “{name}”", { name: it.name })} title="" variant="secondary" size="sm" onClick={() => onDownload(it)} />
          </Tooltip>
        </>
      );
    }
  }

  return (
    <li className="xp-row" data-v={view.k} data-ask={asking || undefined}>
      <Thumb it={it} />
      <div className="body">
        <strong title={it.name}>{it.name}</strong>
        <div className="m">{meta}</div>
      </div>
      <div className="act">{act}</div>
    </li>
  );
}

const GLYPH: Record<Item["kind"], HugeIcon> = { video: Video01Icon, audio: MusicNote01Icon, image: Image01Icon };

/** 缩略图：已经在缓存里的直接显示；要等的读到后 150ms 淡入（面板里取下限，配方 l4） */
function Thumb({ it }: { it: Item }) {
  const src = it.kind === "image" ? it.url : it.img || it.probe?.thumbnail || "";
  const ref = useRef<HTMLImageElement>(null);
  const [ok, setOk] = useState<"" | "now" | "fade">("");
  const [bad, setBad] = useState(false);
  useLayoutEffect(() => {
    setBad(false);
    setOk(ref.current?.complete && ref.current.naturalWidth ? "now" : "");
  }, [src]);
  return (
    <span className="xp-th" data-kind={it.kind}>
      <Icon icon={GLYPH[it.kind]} size={16} />
      {src && !bad && (
        <img
          ref={ref}
          src={src}
          alt=""
          referrerPolicy="no-referrer"
          data-ok={ok || undefined}
          onLoad={(e) => {
            setOk((v) => v || "fade");
            // 图片：读到了顺便记下尺寸，面板和网页上都显示
            const im = e.currentTarget;
            if (it.kind === "image" && !it.dims && im.naturalWidth) send({ t: "dims", itemId: it.id, dims: [im.naturalWidth, im.naturalHeight] }).catch(() => undefined);
          }}
          onError={() => setBad(true)}
        />
      )}
    </span>
  );
}

/** 进度环（16px）：p 0–1；busy 时是一个呼吸的点 */
function Ring({ p, busy }: { p: number; busy: boolean }) {
  return (
    <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden className="xp-ringsvg">
      <circle cx="8" cy="8" r="6" fill="none" stroke="rgba(0,0,0,.12)" strokeWidth="2" />
      {busy ? (
        <circle className="cp-pulse" cx="8" cy="8" r="2.5" fill="var(--ink-3)" />
      ) : (
        <circle cx="8" cy="8" r="6" fill="none" stroke="var(--accent)" strokeWidth="2" pathLength={100} strokeDasharray={`${Math.max(0, Math.min(1, p)) * 100} 100`} strokeLinecap="round" transform="rotate(-90 8 8)" />
      )}
      {/* 悬停时环里出现一个小方块：点一下就是停止 */}
      <rect className="sq" x="5.6" y="5.6" width="4.8" height="4.8" rx="1" fill="var(--ink)" />
    </svg>
  );
}
