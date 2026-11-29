




import { AiBrain01Icon, ArrowRight01Icon, Folder01Icon, RefreshIcon, SquareArrowUpRight02Icon, StopIcon } from "@hugeicons/core-free-icons";
import { useCallback, useEffect, useMemo, useRef, useState, type UIEvent } from "react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Select } from "@/components/ui/select";
import { ThinkingLoader } from "@/components/ui/thinking-loader";
import { decimal, N_, t } from "@/i18n";
import { NexusVLLogo, Icon, StepTimeline, type Step } from "@/parts";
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

const GOOD_ENOUGH = 0.03;
const MODEL_KEY = "nexusvl:aiModel";

const pct = (x: number) => `${decimal(x * 100, 1)}%`;
const kTokens = (n: number) => (n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));



type Replay = { base: string; token: string };
const replayGet = (r: Replay, path: string, signal?: AbortSignal) => fetch(`${r.base}${path}`, { headers: { "x-nexusvl-token": r.token }, signal });
const replayJson = async <T,>(r: Replay, path: string, signal?: AbortSignal): Promise<T> => {
  const x = await replayGet(r, path, signal);
  if (!x.ok) throw new Error(`HTTP ${x.status}`);
  return x.json();
};
const enterUrl = (r: Replay, to: string) => `${r.base}/__nexusvl/enter?${new URLSearchParams({ t: r.token, to })}`;


async function blobUrl(r: Replay, path: string, signal?: AbortSignal): Promise<string> {
  const x = await replayGet(r, path, signal);
  if (!x.ok) throw new Error(`HTTP ${x.status}`);
  return URL.createObjectURL(await x.blob());
}


const TRASH = /Mac/.test(navigator.platform) ? N_("Trash§legacy-a9ca8151") : /Win/.test(navigator.platform) ? N_("Recycle Bin") : N_("Trash§legacy-dbd65e77");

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


  useEffect(() => {
    if (site == null) return;
    let live = true;
    setManifest(null);
    setOriginal("");
    setPage(0);
    send<{ url: string; base: string; token: string }>({ t: "site-base", id: site })
      .then(async (r) => {
        const rp = { base: r.base, token: r.token };
        const m = await replayJson<Manifest>(rp, "/__nexusvl/manifest");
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
    blobUrl(replay, `/__nexusvl/${cur.shot}`)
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


  const running = phase === "read" || phase === "write" || phase === "shot";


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
        ? await replayJson<Outline>(replay, `/__nexusvl/${cur.outline}`, ctl.signal)
        : { url: cur.url, title: cur.title, width: 1280, height: 0, text: "(no outline recorded for this page)", assets: [], svgs: [], fonts: [] };
      const { urls, sliceH } = await slices(original, o.width);
      let messages: Message[] = firstMessages(o, urls, sliceH);
      for (let n = 1; n <= MAX_ROUNDS; n++) {
        setRound(n);
        setPhase("write");
        setWritten(0);
        const { text, tokens } = await callModel(gateway, model, messages, (s) => setWritten(s.length), ctl.signal);
        const files = parseFiles(text);
        if (!files.some((f) => f.path === "index.html")) throw new Error(t("The model didn't return an index.html as asked. Try another model."));
        setPhase("shot");
        await write(files, o, n === 1);
        const shot: string = await send<string>({ t: "ai-shot", url: enterUrl(replay, "/__nexusvl/project/index.html"), width: o.width });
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
      if (!stopped) setErr((e as Error).message || t("Couldn't rebuild it"));
    } finally {
      ac.current = null;
    }
  };


  const finish = async (done: Round[], o: Outline | null) => {
    if (!done.length) return;
    const b = done.reduce((x, y) => (y.diff < x.diff ? y : x));
    setBest(b.n);
    if (b.n !== done[done.length - 1].n && replay) {
      const outline = o ?? (cur?.outline ? await replayJson<Outline>(replay, `/__nexusvl/${cur.outline}`) : null);
      if (outline) await write(b.files, outline, false);
    }
  };

  const stop = () => ac.current?.abort();


  const shown = rounds.find((r) => r.n === best) ?? rounds[rounds.length - 1];
  const tokens = rounds.reduce((s, r) => s + r.tokens, 0);

  const steps: Step[] = useMemo(() => {
    if (phase === "idle") return [];

    const missing = (r?: Round): Step["s"] => (r ? "done" : phase === "err" ? "err" : "todo");
    const list: Step[] = [{ label: t("Read the recorded page"), s: phase === "read" ? "now" : phase === "err" && !rounds.length && round === 0 ? "err" : "done" }];
    const finished = phase === "done" || phase === "stopped" || phase === "err";
    const upto = finished ? rounds.length : Math.max(round, 1);
    for (let n = 1; n <= upto; n++) {
      const r = rounds.find((x) => x.n === n);
      const active = !finished && n === round;
      list.push({
        label: t("Round {n}: write the project", { n }),
        s: r || (active && phase === "shot") ? "done" : active ? (phase === "write" ? "now" : "todo") : missing(r),
        sub: active && phase === "write" ? t("{n} characters written", { n: written }) : undefined,
      });
      list.push({
        label: t("Round {n}: compare", { n }),
        s: r ? "done" : active && phase === "shot" ? "now" : missing(r),
        sub: r ? t("{pct} different from the original", { pct: pct(r.diff) }) : undefined,
      });
    }
    return list;
  }, [phase, round, rounds, written]);

  const status =
    phase === "read"
      ? t("Reading the recorded page…")
      : phase === "write"
        ? t("Round {n}: the model is writing the project…", { n: round })
        : phase === "shot"
          ? t("Round {n}: comparing a screenshot with the original…", { n: round })
          : "";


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
          icon={problem === "nosites" ? AiBrain01Icon : <NexusVLLogo size={36} />}
          title={problem === "magpie" ? t("magpie not found") : problem === "app" ? t("NexusVL isn't open") : t("No cloned sites in the Library yet")}
          text={
            problem === "magpie"
              ? t("Rebuilding with AI goes through magpie's model gateway on this computer. Open magpie and try again.")
              : problem === "app"
                ? t("Cloned sites live in the NexusVL Library. Open NexusVL and try again.")
                : t("First right-click a page and choose “Clone site…”, then come back once it's recorded.")
          }
          action={
            <Button variant="secondary" size="sm" icon={<Icon icon={RefreshIcon} size={14} />} onClick={check}>
              {t("Check again")}
            </Button>
          }
        />
      </div>
    );

  const siteInfo = sites.find((s) => s.id === site);

  const hasProject = !!siteInfo?.project || rounds.length > 0;
  return (
    <div className="ai">
      <header className="ai-head">
        <NexusVLLogo size={22} />
        <h1>{t("Rebuild with AI as an editable project")}</h1>
        <span className="ai-via">{t("Via magpie on this computer")}</span>
      </header>

      <section className="ai-pick" aria-label={t("What to rebuild")}>
        <Select
          label={t("Cloned site")}
          disabled={running}
          value={site != null ? String(site) : null}
          onChange={(v) => setSite(Number(v))}
          options={sites.map((s) => ({ value: String(s.id), label: s.title, description: `${new URL(s.url).host} · ${s.when}` }))}
        />
        <Select
          label={t("Page")}
          disabled={running || pages.length < 2}
          value={String(page)}
          onChange={(v) => setPage(Number(v))}
          options={pages.map((p, i) => ({ value: String(i), label: p.title || p.url, description: new URL(p.url).pathname }))}
        />
        <Select label={t("Model")} disabled={running} value={model} onChange={pickModel} options={models.map((m) => ({ value: m.id, label: m.name, description: m.id }))} />
        <div className="ai-go">
          {running ? (
            <Button variant="secondary" icon={<Icon icon={StopIcon} size={15} />} onClick={stop}>
              {t("Stop")}
            </Button>
          ) : (
            <Button className="cp-pill" disabled={!cur || !original || !model} icon={<Icon icon={ArrowRight01Icon} size={15} />} onClick={start}>
              {rounds.length ? t("Rebuild again") : t("Start§legacy-d2bb025a")}
            </Button>
          )}
        </div>
        <p className="ai-note">
          {t("The page's screenshots and text are sent to the model you pick in magpie, using your magpie quota. Each result is compared with the original by screenshot and revised if it's far off, up to {n} rounds.", { n: MAX_ROUNDS })}
          {cur && !cur.outline && <> {t("This page was recorded by an older version and has no outline, so the AI works from screenshots only and the result will be rougher.")}</>}
          {hasProject && !running && <> {t("This site already has an AI-rebuilt project. When you start, the old one is moved to the {trash} as a whole.", { trash: t(TRASH) })}</>}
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
                  ? t("Done. Round {n} came closest to the original, {pct} different.", { n: shown.n, pct: pct(shown.diff) })
                  : phase === "stopped"
                    ? shown
                      ? t("Stopped. Kept round {n} ({pct} different).", { n: shown.n, pct: pct(shown.diff) })
                      : t("Stopped before a project was written.")
                    : err}
              </span>
            )}
            {tokens > 0 && <span className="ai-tokens">{t("{n} tokens used", { n: kTokens(tokens) })}</span>}
            <span className="ai-actions">
              {shown && !running && (
                <>
                  <Button variant="secondary" size="sm" icon={<Icon icon={Folder01Icon} size={14} />} onClick={() => send({ t: "open", target: { asset: site } }).catch(() => undefined)}>
                    {t("View in NexusVL")}
                  </Button>
                  <Button size="sm" className="cp-pill" icon={<Icon icon={SquareArrowUpRight02Icon} size={14} />} onClick={() => replay && window.open(enterUrl(replay, "/__nexusvl/project/"), "_blank", "noopener")}>
                    {t("Open project")}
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
            {t("Original§legacy-cde7a591")}
            {siteInfo && <span>{new URL(cur?.url || siteInfo.url).host}</span>}
          </figcaption>
          <div className="ai-shot" ref={left} onScroll={sync("l")}>
            {original && <img src={original} alt={t("Full-page screenshot of the original page")} />}
          </div>
        </figure>
        <figure>
          <figcaption>
            {t("AI rebuild")}
            {shown && <span>{t("Round {n} · {pct} different", { n: shown.n, pct: pct(shown.diff) })}</span>}
          </figcaption>
          <div className="ai-shot" ref={right} onScroll={sync("r")}>
            {shown ? (
              <img src={shown.shot} alt={t("Full-page screenshot of the AI-rebuilt project")} />
            ) : (
              <div className="ai-empty">{running ? <ThinkingLoader phases={[status]} phase={0} size="sm" /> : t("After you click Start, what the AI writes appears here.")}</div>
            )}
          </div>
        </figure>
      </section>
    </div>
  );
}
