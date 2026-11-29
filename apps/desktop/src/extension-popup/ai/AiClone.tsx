// 用 AI 复刻成可改的工程（插件里的一个标签页，docs/DESIGN.md 第 8 节「用 AI 复刻」）。
// 选一个复刻过的网站、哪一页、magpie 里的哪个模型，点「开始」：模型照录下的截图和网页大纲写一个静态工程，
// NexusCaptae 写进复刻文件夹的 project/，在录制窗口那样的小窗口里截图，和原网页对照，差得多就把差别发回去再改，最多 3 轮，留下差得最少的那一轮。
// 版式：上面一块选择（affectUI Select、Button），中间一行状态（ThinkingLoader）和步骤（StepTimeline，和下载页同一个），下面两张截图并排、一起滚动。
// 动效只有组件自带的（ThinkingLoader 的转圈和换字、StepTimeline 的画勾），这一页不加别的。
import { AiBrain01Icon, ArrowRight01Icon, Folder01Icon, RefreshIcon, SquareArrowUpRight02Icon, StopIcon } from "@hugeicons/core-free-icons";
import { useCallback, useEffect, useMemo, useRef, useState, type UIEvent } from "react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Select } from "@/components/ui/select";
import { ThinkingLoader } from "@/components/ui/thinking-loader";
import { decimal, N_, t } from "@/i18n";
import { NexusCaptaeLogo, Icon, StepTimeline, type Step } from "@/parts";
import { send } from "../bridge";
import {
  callModel,
  compare,
  firstMessages,
  listModels,
  nextMessages,
  parseFiles,
  slices,
  usedAssets,
  usedSvgs,
  type Manifest,
  type Message,
  type Model,
  type Outline,
  type ProjectFile,
  type Round,
} from "./engine";

type SiteItem = { id: number; title: string; url: string; pages: number; when: string; project: boolean };
type Problem = "magpie" | "app" | "nosites" | null;
type Phase = "idle" | "read" | "write" | "shot" | "done" | "stopped" | "err";

const MAX_ROUNDS = 3;
/** 差得比这少就不再改 */
const GOOD_ENOUGH = 0.03;
const MODEL_KEY = "nexuscapta:aiModel";

const pct = (x: number) => `${decimal(x * 100, 1)}%`;
const kTokens = (n: number) => (n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));

/** 回放服务（site.rs）：地址和这次的访问令牌。读清单、截图、大纲时令牌放在 x-nexuscapta-token 头里；
 *  在浏览器里打开（工程预览、截工程的图）用入口地址 /__nexuscapta/enter，先换成 cookie 再跳过去 */
type Replay = { base: string; token: string };
const replayGet = (r: Replay, path: string, signal?: AbortSignal) => fetch(`${r.base}${path}`, { headers: { "x-nexuscapta-token": r.token }, signal });
const replayJson = async <T,>(r: Replay, path: string, signal?: AbortSignal): Promise<T> => {
  const x = await replayGet(r, path, signal);
  if (!x.ok) throw new Error(`HTTP ${x.status}`);
  return x.json();
};
const enterUrl = (r: Replay, to: string) => `${r.base}/__nexuscapta/enter?${new URLSearchParams({ t: r.token, to })}`;

/** 网址 → 同一张图的 blob: 地址：从回放服务（127.0.0.1）读的图画到 canvas 上会被当成跨域、读不出像素，先取成 blob */
async function blobUrl(r: Replay, path: string, signal?: AbortSignal): Promise<string> {
  const x = await replayGet(r, path, signal);
  if (!x.ok) throw new Error(`HTTP ${x.status}`);
  return URL.createObjectURL(await x.blob());
}

/** 系统里废纸篓的叫法（插件页拿不到桌面端的 lib/os，照 navigator.platform 认，和 lib/os.ts 的 TRASH 同一套说法） */
const TRASH = /Mac/.test(navigator.platform) ? N_("废纸篓") : /Win/.test(navigator.platform) ? N_("回收站") : N_("回收站§GNOME、KDE 里的叫法（英文是 Trash）");

export function AiClone() {
  const params = useMemo(() => new URLSearchParams(location.search), []);
  const [problem, setProblem] = useState<Problem>(null);
  const [checking, setChecking] = useState(true);
  const [gateway, setGateway] = useState("");
  const [models, setModels] = useState<Model[]>([]);
  const [model, setModel] = useState(() => localStorage.getItem(MODEL_KEY) || "");
  const [sites, setSites] = useState<SiteItem[]>([]);
  const [site, setSite] = useState<number | null>(Number(params.get("asset")) || null);
  const [replay, setReplay] = useState<Replay | null>(null);
  const [manifest, setManifest] = useState<Manifest | null>(null);
  const [page, setPage] = useState(0);
  const [original, setOriginal] = useState("");

  const [phase, setPhase] = useState<Phase>("idle");
  const [round, setRound] = useState(0);
  const [written, setWritten] = useState(0);
  const [rounds, setRounds] = useState<Round[]>([]);
  const [best, setBest] = useState<number | null>(null);
  const [err, setErr] = useState("");
  const ac = useRef<AbortController | null>(null);

  /* ---------- 开始前：magpie、NexusCaptae、复刻过的网站 ---------- */
  const check = useCallback(async () => {
    setChecking(true);
    setProblem(null);
    try {
      const g = await send<{ url: string }>({ t: "magpie" }).catch(() => null);
      if (!g) return setProblem("magpie");
      const ms = await listModels(g.url).catch(() => null);
      if (!ms || !ms.length) return setProblem("magpie");
      setGateway(g.url);
      setModels(ms);
      setModel((m) => (ms.some((x) => x.id === m) ? m : ms[0].id));
      const list = await send<SiteItem[]>({ t: "web-sites" }).catch(() => null);
      if (!list) return setProblem("app");
      if (!list.length) return setProblem("nosites");
      setSites(list);
      setSite((s) => (s && list.some((x) => x.id === s) ? s : list[0].id));
    } finally {
      setChecking(false);
    }
  }, []);
  useEffect(() => {
    check();
  }, [check]);

  // 选了网站：起回放服务，读清单和第一页的截图
  useEffect(() => {
    if (site == null) return;
    let live = true;
    setManifest(null);
    setOriginal("");
    setPage(0);
    send<{ url: string; base: string; token: string }>({ t: "site-base", id: site })
      .then(async (r) => {
        const rp = { base: r.base, token: r.token };
        const m = await replayJson<Manifest>(rp, "/__nexuscapta/manifest");
        if (!live) return;
        setReplay(rp);
        setManifest(m);
      })
      .catch((e: Error) => live && setErr(e.message));
    return () => {
      live = false;
    };
  }, [site]);
  const pages = manifest?.pages.filter((p) => p.shot) ?? [];
  const cur = pages[page];
  useEffect(() => {
    if (!replay || !cur) return;
    let live = true,
      made = "";
    blobUrl(replay, `/__nexuscapta/${cur.shot}`)
      .then((u) => {
        made = u;
        if (live) setOriginal(u);
      })
      .catch(() => undefined);
    return () => {
      live = false;
      if (made) URL.revokeObjectURL(made);
    };
  }, [replay, cur]);

  const pickModel = (id: string) => {
    setModel(id);
    localStorage.setItem(MODEL_KEY, id);
  };

  /* ---------- 复刻 ---------- */
  const running = phase === "read" || phase === "write" || phase === "shot";

  /** 写进 project/。fresh：这次复刻的第一轮，已有的工程整个移进废纸篓；之后几轮（和最后留下最好的那一轮）直接覆盖这次写的 */
  const write = async (files: ProjectFile[], o: Outline, fresh: boolean) => {
    const r = await send<{ copied: number }>({ t: "site-project", id: site, fresh, clear: !fresh, files: [...files, ...usedSvgs(files, o)], copies: usedAssets(files, o) });
    setSites((list) => list.map((x) => (x.id === site ? { ...x, project: true } : x)));
    return r;
  };

  const start = async () => {
    if (!cur || site == null || !replay) return;
    const ctl = new AbortController();
    ac.current = ctl;
    setErr("");
    setRounds([]);
    setBest(null);
    setRound(0);
    setPhase("read");
    const done: Round[] = [];
    try {
      const o: Outline = cur.outline
        ? await replayJson<Outline>(replay, `/__nexuscapta/${cur.outline}`, ctl.signal)
        : { url: cur.url, title: cur.title, width: 1280, height: 0, text: "(no outline recorded for this page)", assets: [], svgs: [], fonts: [] };
      const { urls, sliceH } = await slices(original, o.width);
      let messages: Message[] = firstMessages(o, urls, sliceH);
      for (let n = 1; n <= MAX_ROUNDS; n++) {
        setRound(n);
        setPhase("write");
        setWritten(0);
        const { text, tokens } = await callModel(gateway, model, messages, (s) => setWritten(s.length), ctl.signal);
        const files = parseFiles(text);
        if (!files.some((f) => f.path === "index.html")) throw new Error(t("模型没有按要求交回 index.html，换一个模型再试试。"));
        setPhase("shot");
        await write(files, o, n === 1);
        const shot: string = await send<string>({ t: "ai-shot", url: enterUrl(replay, "/__nexuscapta/project/index.html"), width: o.width });
        if (ctl.signal.aborted) break;
        const c = await compare(original, shot, o.width);
        const r: Round = { n, files, shot, diff: c.diff, regions: c.regions, tokens };
        done.push(r);
        setRounds([...done]);
        if (c.diff <= GOOD_ENOUGH || n === MAX_ROUNDS) break;
        messages = nextMessages(messages, r, (await slices(c.marked, o.width)).urls, o);
      }
      await finish(done, o);
      setPhase("done");
    } catch (e) {
      const stopped = ctl.signal.aborted;
      if (done.length) await finish(done, null).catch(() => undefined);
      setPhase(stopped ? "stopped" : "err");
      if (!stopped) setErr((e as Error).message || t("没复刻成"));
    } finally {
      ac.current = null;
    }
  };

  /** 留下差得最少的那一轮：不是最后一轮的话把它重新写回 project/ */
  const finish = async (done: Round[], o: Outline | null) => {
    if (!done.length) return;
    const b = done.reduce((x, y) => (y.diff < x.diff ? y : x));
    setBest(b.n);
    if (b.n !== done[done.length - 1].n && replay) {
      const outline = o ?? (cur?.outline ? await replayJson<Outline>(replay, `/__nexuscapta/${cur.outline}`) : null);
      if (outline) await write(b.files, outline, false);
    }
  };

  const stop = () => ac.current?.abort();

  /* ---------- 画面 ---------- */
  const shown = rounds.find((r) => r.n === best) ?? rounds[rounds.length - 1];
  const tokens = rounds.reduce((s, r) => s + r.tokens, 0);

  const steps: Step[] = useMemo(() => {
    if (phase === "idle") return [];
    // 没做完的那一步：出错了画成错，停下的画成没开始
    const missing = (r?: Round): Step["s"] => (r ? "done" : phase === "err" ? "err" : "todo");
    const list: Step[] = [{ label: t("读录下的网页"), s: phase === "read" ? "now" : phase === "err" && !rounds.length && round === 0 ? "err" : "done" }];
    const finished = phase === "done" || phase === "stopped" || phase === "err";
    const upto = finished ? rounds.length : Math.max(round, 1);
    for (let n = 1; n <= upto; n++) {
      const r = rounds.find((x) => x.n === n);
      const active = !finished && n === round;
      list.push({
        label: t("第 {n} 轮：写工程", { n }),
        s: r || (active && phase === "shot") ? "done" : active ? (phase === "write" ? "now" : "todo") : missing(r),
        sub: active && phase === "write" ? t("已写 {n} 个字", { n: written }) : undefined,
      });
      list.push({
        label: t("第 {n} 轮：截图对照", { n }),
        s: r ? "done" : active && phase === "shot" ? "now" : missing(r),
        sub: r ? t("和原网页差 {pct}", { pct: pct(r.diff) }) : undefined,
      });
    }
    return list;
  }, [phase, round, rounds, written]);

  const status =
    phase === "read"
      ? t("正在读录下的网页…")
      : phase === "write"
        ? t("第 {n} 轮：模型在写工程…", { n: round })
        : phase === "shot"
          ? t("第 {n} 轮：截图和原网页对照…", { n: round })
          : "";

  // 两张截图一起滚（按比例）
  const left = useRef<HTMLDivElement>(null);
  const right = useRef<HTMLDivElement>(null);
  const syncing = useRef(false);
  const sync = (from: "l" | "r") => (e: UIEvent<HTMLDivElement>) => {
    if (syncing.current) return void (syncing.current = false);
    const a = e.currentTarget,
      b = from === "l" ? right.current : left.current;
    if (!b) return;
    const k = a.scrollTop / Math.max(1, a.scrollHeight - a.clientHeight);
    syncing.current = true;
    b.scrollTop = k * (b.scrollHeight - b.clientHeight);
  };

  if (checking) return <div className="ai ai-center" aria-busy="true" />;
  if (problem)
    return (
      <div className="ai ai-center">
        <EmptyState
          icon={problem === "nosites" ? AiBrain01Icon : <NexusCaptaeLogo size={36} />}
          title={problem === "magpie" ? t("没找到 magpie") : problem === "app" ? t("NexusCaptae 没有打开") : t("素材库里还没有复刻的网站")}
          text={
            problem === "magpie"
              ? t("用 AI 复刻要经过这台电脑上 magpie 的模型网关。打开 magpie 后再试。")
              : problem === "app"
                ? t("复刻的网站在 NexusCaptae 的素材库里，打开 NexusCaptae 后再试。")
                : t("先在网页上点右键「复刻整站…」，录好以后再来。")
          }
          action={
            <Button variant="secondary" size="sm" icon={<Icon icon={RefreshIcon} size={14} />} onClick={check}>
              {t("再检查一次")}
            </Button>
          }
        />
      </div>
    );

  const siteInfo = sites.find((s) => s.id === site);
  // 已经有 AI 复刻的工程（以前做的、这一页刚做的）：再开始一次，旧的整个移进废纸篓
  const hasProject = !!siteInfo?.project || rounds.length > 0;
  return (
    <div className="ai">
      <header className="ai-head">
        <NexusCaptaeLogo size={22} />
        <h1>{t("用 AI 复刻成可改的工程")}</h1>
        <span className="ai-via">{t("经这台电脑上的 magpie")}</span>
      </header>

      <section className="ai-pick" aria-label={t("复刻什么")}>
        <Select
          label={t("复刻过的网站")}
          disabled={running}
          value={site != null ? String(site) : null}
          onChange={(v) => setSite(Number(v))}
          options={sites.map((s) => ({ value: String(s.id), label: s.title, description: `${new URL(s.url).host} · ${s.when}` }))}
        />
        <Select
          label={t("哪一页")}
          disabled={running || pages.length < 2}
          value={String(page)}
          onChange={(v) => setPage(Number(v))}
          options={pages.map((p, i) => ({ value: String(i), label: p.title || p.url, description: new URL(p.url).pathname }))}
        />
        <Select label={t("模型")} disabled={running} value={model} onChange={pickModel} options={models.map((m) => ({ value: m.id, label: m.name, description: m.id }))} />
        <div className="ai-go">
          {running ? (
            <Button variant="secondary" icon={<Icon icon={StopIcon} size={15} />} onClick={stop}>
              {t("停止")}
            </Button>
          ) : (
            <Button className="cp-pill" disabled={!cur || !original || !model} icon={<Icon icon={ArrowRight01Icon} size={15} />} onClick={start}>
              {rounds.length ? t("重新复刻") : t("开始")}
            </Button>
          )}
        </div>
        <p className="ai-note">
          {t("网页的截图和文字会发给 magpie 里选的模型，用的是 magpie 里的额度。写好以后截图和原网页对照，差得多就再改，最多 {n} 轮。", { n: MAX_ROUNDS })}
          {cur && !cur.outline && <> {t("这一页是旧版录的，没有网页大纲，只能照截图写，会差一些。")}</>}
          {hasProject && !running && <> {t("这个网站已经有 AI 复刻的工程，开始以后旧的会整个移到{trash}。", { trash: t(TRASH) })}</>}
        </p>
      </section>

      {phase !== "idle" && (
        <section className="ai-run" aria-live="polite">
          <div className="ai-status">
            {running ? (
              <ThinkingLoader phases={[status]} phase={0} variant="plain" size="sm" />
            ) : (
              <span className="ai-result" data-tone={phase === "err" ? "err" : phase === "stopped" ? "warn" : "ok"}>
                {phase === "done" && shown
                  ? t("好了：第 {n} 轮和原网页最接近，差 {pct}。", { n: shown.n, pct: pct(shown.diff) })
                  : phase === "stopped"
                    ? shown
                      ? t("停下了，留下了第 {n} 轮（差 {pct}）。", { n: shown.n, pct: pct(shown.diff) })
                      : t("停下了，还没有写出工程。")
                    : err}
              </span>
            )}
            {tokens > 0 && <span className="ai-tokens">{t("已用 {n} token", { n: kTokens(tokens) })}</span>}
            <span className="ai-actions">
              {shown && !running && (
                <>
                  <Button variant="secondary" size="sm" icon={<Icon icon={Folder01Icon} size={14} />} onClick={() => send({ t: "open", target: { asset: site } }).catch(() => undefined)}>
                    {t("在 NexusCaptae 里查看")}
                  </Button>
                  <Button size="sm" className="cp-pill" icon={<Icon icon={SquareArrowUpRight02Icon} size={14} />} onClick={() => replay && window.open(enterUrl(replay, "/__nexuscapta/project/"), "_blank", "noopener")}>
                    {t("打开工程")}
                  </Button>
                </>
              )}
            </span>
          </div>
          <StepTimeline steps={steps} />
        </section>
      )}

      <section className="ai-compare">
        <figure>
          <figcaption>
            {t("原网页")}
            {siteInfo && <span>{new URL(cur?.url || siteInfo.url).host}</span>}
          </figcaption>
          <div className="ai-shot" ref={left} onScroll={sync("l")}>
            {original && <img src={original} alt={t("原网页的整页截图")} />}
          </div>
        </figure>
        <figure>
          <figcaption>
            {t("AI 复刻的")}
            {shown && <span>{t("第 {n} 轮 · 差 {pct}", { n: shown.n, pct: pct(shown.diff) })}</span>}
          </figcaption>
          <div className="ai-shot" ref={right} onScroll={sync("r")}>
            {shown ? (
              <img src={shown.shot} alt={t("AI 复刻的工程的整页截图")} />
            ) : (
              <div className="ai-empty">{running ? <ThinkingLoader phases={[status]} phase={0} size="sm" /> : t("点「开始」以后，这里显示 AI 写出来的样子。")}</div>
            )}
          </div>
        </figure>
      </section>
    </div>
  );
}
