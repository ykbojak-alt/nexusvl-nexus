



import { Add01Icon, Logout01Icon } from "@hugeicons/core-free-icons";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { TextField } from "@/components/ui/text-field";
import { lang, LANGS, N_, t, tAny } from "@/i18n";
import { errText, invoke, platform } from "@/lib/bridge";
import { normalizeUrl } from "@/lib/detect";
import { bare, dayLabel, etaText, home, whenLabel } from "@/lib/format";
import { notify } from "@/lib/notify";
import { blockedText, checkUpdate, downloadUpdate, openRelease, requestRestart } from "@/lib/appUpdate";
import { effectiveLang, getSystemLang, loadDeps, onEvent, setSettings, useApp } from "@/lib/store";
import type { EngineReport, EngineStatus, LoginSite, ProxyStatus, Settings } from "@/lib/types";
import { installWhisper, modelInfo, useWhisper, WHISPER_MODELS } from "@/lib/whisper";
import { Collapse, Icon, ProgressBar, SiteIcon } from "@/parts";
import { restartOnboarding } from "@/dialogs/Onboarding";
import { Phones } from "@/dialogs/SettingsPhones";
import { openSiteLogin, takeSettingsAt } from "@/shell/actions";
import "./settings-login.css";



let refocusLanguage = false;
const langFocus: { current: HTMLElement | null } = { current: null };

export function SettingsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const s = useApp((st) => st.settings);
  useEffect(() => {
    if (open) loadDeps();
  }, [open]);
  return (
    <Dialog
      className="cp"
      open={open}
      onOpenChange={(o) => !o && onClose()}
      size="lg"
      title={t("Settings")}
      closeLabel={t("Close")}
      initialFocus={langFocus}
      footer={
        <Button className="cp-pill" data-autofocus onClick={onClose}>
          {t("Done§legacy-c0b3fbff")}
        </Button>
      }
    >
      {s && <Body s={s} open={open} />}
    </Dialog>
  );
}

function Body({ s, open }: { s: Settings; open: boolean }) {
  return (
    <div className="cp-set">
      <h3 className="cp-set-h">{t("General")}</h3>
      <div className="cp-group">
        <Language s={s} />
        <Appearance s={s} />
      </div>

      <h3 className="cp-set-h">{t("Downloads§legacy-48a35755")}</h3>
      <div className="cp-group">
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("Ask to download when I copy a link")}
            description={t("When you copy a video link and come back to NexusVL within 1 minute, it asks above the link field")}
            checked={s.clipboard}
            onChange={(e) => setSettings({ clipboard: e.target.checked })}
          />
        </div>
        <Row title={t("Simultaneous downloads")} sub={t("How many to download at the same time")}>
          <Select
            size="sm"
            aria-label={t("Simultaneous downloads")}
            className="cp-set-select"
            value={String(s.concurrency)}
            onChange={(v) => setSettings({ concurrency: Number(v) })}
            options={[1, 2, 3, 4, 5, 6].map((n) => ({ value: String(n), label: t("{n} at a time§legacy-133417c5", { n }) }))}
          />
        </Row>
        <Row title={t("Download acceleration")} sub={t("Downloads large files in several parts at once, faster on a good connection")}>
          <Select
            size="sm"
            aria-label={t("Download acceleration")}
            className="cp-set-select"
            value={String(s.threads)}
            onChange={(v) => setSettings({ threads: Number(v) })}
            options={[
              { value: "4", label: t("Standard") },
              { value: "8", label: t("Faster§legacy-e111c5a1") },
              { value: "16", label: t("Fastest") },
            ]}
          />
        </Row>
        <SaveDir s={s} />
      </div>

      <LoginSites s={s} open={open} />

      <h3 className="cp-set-h">{t("Network")}</h3>
      <div className="cp-group">
        <Proxy s={s} open={open} />
      </div>

      <h3 className="cp-set-h">{t("Download engine")}</h3>
      <div className="cp-group">
        <Engines s={s} open={open} />
      </div>

      <h3 className="cp-set-h" id="set-ai">
        {t("AI model")}
      </h3>
      <div className="cp-group">
        <AiModel s={s} open={open} />
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("File new downloads automatically")}
            description={t("After you organize your library with AI, new downloads are filed into your categories in the background")}
            checked={s.aiAutoCategorize ?? true}
            onChange={(e) => setSettings({ aiAutoCategorize: e.target.checked })}
          />
        </div>
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("Send thumbnails when the title says too little")}
            description={t("When an item's title is just an account name or similar, its thumbnail is sent to the model while organizing. It isn't sent if the model can't read images")}
            checked={s.aiSendCovers ?? true}
            onChange={(e) => setSettings({ aiSendCovers: e.target.checked })}
          />
        </div>
      </div>

      <h3 className="cp-set-h">{t("Subtitles")}</h3>
      <div className="cp-group">
        <Whisper />
      </div>

      <h3 className="cp-set-h">{t("Text-to-speech")}</h3>
      <div className="cp-group">
        <Tts s={s} />
      </div>

      <h3 className="cp-set-h">{t("AI assistant")}</h3>
      <div className="cp-group">
        <div className="cp-set-sw">
          <Switch placement="end" label={t("Let AI assistants use NexusVL§legacy-9451e562")} description={t("Claude, Cursor and others can download and search your Library for you")} checked={s.mcpOn} onChange={(e) => setSettings({ mcpOn: e.target.checked })} />
        </div>
      </div>

      <h3 className="cp-set-h">{t("Local video generation (WanGP)")}</h3>
      <div className="cp-group">
        <WanGP s={s} open={open} />
      </div>

      <h3 className="cp-set-h">{t("Screen recording")}</h3>
      <div className="cp-group">
        <Recording s={s} />
      </div>

      <Phones open={open} />

      <AboutNexusVL s={s} />

      <h3 className="cp-set-h">{t("Help")}</h3>
      <div className="cp-group">
        <Row title={t("Welcome tour")} sub={t("See the intro from the first launch again. The Getting started list comes back to the sidebar too")}>
          <Button variant="secondary" size="sm" className="cp-pill" onClick={restartOnboarding}>
            {t("Show again")}
          </Button>
        </Row>
      </div>
    </div>
  );
}



function Language({ s }: { s: Settings }) {
  const wrap = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!refocusLanguage) return;
    refocusLanguage = false;
    langFocus.current = wrap.current?.querySelector<HTMLElement>("button") ?? null;
  }, []);
  useEffect(() => {
    langFocus.current = null;
  }, []);
  const sys = LANGS.find((l) => l.code === getSystemLang())?.name ?? "English";
  const options = [{ value: "system", label: t("System ({lang})", { lang: sys }) }, ...LANGS.map((l) => ({ value: l.code, label: l.name }))];
  return (
    <Row
      title={
        <>
          {t("Language")}
          {lang() !== "en" && <span className="cp-set-en"> · Language</span>}
        </>
      }
      sub={t("Used for the app, notifications and the command line")}
    >
      <div ref={wrap} style={{ display: "contents" }}>
        <Select
          size="sm"
          aria-label={lang() === "en" ? "Language" : `${t("Language")} · Language`}
          className="cp-set-select lang"
          value={s.language || "system"}
          onChange={(v) => {
            const language = v === "system" ? "" : v;

            refocusLanguage = effectiveLang({ ...s, language }) !== lang();
            setSettings({ language });
          }}
          options={options}
        />
      </div>
    </Row>
  );
}

function Appearance({ s }: { s: Settings }) {
  const options = [
    { value: "system", label: t("System") },
    { value: "light", label: t("Light") },
    { value: "dark", label: t("Dark") },
  ];
  return (
    <Row title={t("Appearance")} sub={t("Light or dark interface")}>
      <Select
        size="sm"
        aria-label={t("Appearance")}
        className="cp-set-select"
        value={s.theme || "system"}
        onChange={(v) => setSettings({ theme: v === "system" ? "" : v })}
        options={options}
      />
    </Row>
  );
}

function Row({ title, sub, children }: { title: ReactNode; sub?: ReactNode; children?: ReactNode }) {
  return (
    <div className="cp-set-row">
      <div>
        <b>{title}</b>
        {sub && <small>{sub}</small>}
      </div>
      {children ?? <span />}
    </div>
  );
}

function SaveDir({ s }: { s: Settings }) {
  const choose = () =>
    invoke<string | null>("choose_save_dir")
      .then((d) => d && notify(t("Save location changed"), home(d)))
      .catch((e) => notify(t("Couldn't change it"), errText(e)));
  return (
    <Row title={t("Save location")} sub={s.saveDir ? home(s.saveDir) : platform === "mac" ? t("Saved by type to Movies / Music / Pictures › NexusVL") : t("Saved by type to Videos / Music / Pictures › NexusVL")}>
      <div className="acts">
        {s.saveDir && (
          <Button variant="ghost" size="sm" onClick={() => setSettings({ saveDir: "" })}>
            {t("Restore default")}
          </Button>
        )}
        <Button variant="secondary" size="sm" className="cp-pill" onClick={choose}>
          {t("Change§legacy-6b01fce4")}
        </Button>
      </div>
    </Row>
  );
}




const BROWSERS = [
  { value: "chrome", label: "Chrome" },
  { value: "safari", label: "Safari" },
  { value: "edge", label: "Edge" },
  { value: "brave", label: "Brave" },
  { value: "firefox", label: "Firefox" },
  { value: "vivaldi", label: "Vivaldi" },
  { value: "opera", label: "Opera" },
  { value: "chromium", label: "Chromium" },
].filter((b) => platform === "mac" || b.value !== "safari");


const SEALED = (b: string) => platform === "win" && (b === "chrome" || b === "edge");


function browserHint(b: string): string {
  if (b === "safari") return t("First turn on NexusVL in “System Settings › Privacy & Security › Full Disk Access”");
  if (b === "firefox") return t("Reads directly, no permission needed");
  if (SEALED(b)) return t("Can't be read on Windows: it encrypts sign-ins so only it can decrypt them. Read Firefox instead");
  if (platform === "win") return t("Close this browser first: it doesn't let other apps read its sign-ins while it's open");
  if (platform === "linux") return t("Decrypted with your system keyring (GNOME Keyring / KWallet). If the keyring is locked, you'll be asked to unlock it");
  return t("The first read shows a Keychain prompt: click “Always Allow”");
}


const COOKIES_NOTE =
  platform === "mac"
    ? N_("For sites you haven't signed in to in NexusVL, download with your browser's sign-in. Chrome shows a Keychain prompt; Safari needs “Full Disk Access” in System Settings. For YouTube, it's still only used when needed")
    : platform === "win"
      ? N_("For sites you haven't signed in to in NexusVL, download with your browser's sign-in. On Windows, Chrome and Edge can't be read (they encrypt sign-ins so only they can decrypt them), so Firefox is recommended. For YouTube, it's still only used when needed")
      : N_("For sites you haven't signed in to in NexusVL, download with your browser's sign-in. Chrome and similar browsers are decrypted with your system keyring (GNOME Keyring / KWallet). For YouTube, it's still only used when needed");


function siteNote(x: LoginSite): string {
  const day = dayLabel(x.at);
  if (x.state === "in") return [day && t("Signed in {day}", { day }), x.gain].filter(Boolean).join(" · ");
  if (x.state === "verified") return day ? t("Verified {day}", { day }) : t("Verified§legacy-e7fb8576");
  return x.note || x.gain || "";
}

const siteState = (x: LoginSite) => (x.state === "in" ? t("Signed in") : x.state === "verified" ? t("Verified§legacy-e7fb8576") : t("Not signed in"));

function LoginSites({ s, open }: { s: Settings; open: boolean }) {
  const [sites, setSites] = useState<LoginSite[] | null>(null);
  const [other, setOther] = useState(false);
  const [url, setUrl] = useState("");
  const load = () =>
    invoke<LoginSite[]>("login_sites")
      .then(setSites)
      .catch(() => setSites(null));
  useEffect(() => {
    if (open) load();
    else setOther(false);
  }, [open]);

  useEffect(() => onEvent("login", (ev) => void (open && ev.state !== "open" && load())), [open]);
  if (!sites) return null;

  const logout = (x: LoginSite) =>
    invoke("login_logout", { site: x.site })
      .then(() => {
        notify(x.state === "verified" ? t("Cleared verification for {site}", { site: tAny(x.name) }) : t("Signed out of {site}", { site: tAny(x.name) }), t("The sign-in saved on this computer was deleted"));
        return load();
      })
      .catch((e) => notify(t("Couldn't sign out"), errText(e)));
  const typed = normalizeUrl(url);
  const openOther = () => {
    if (!typed) return;
    openSiteLogin({ url: typed }).then((ok) => {
      if (ok) {
        setUrl("");
        setOther(false);
      }
    });
  };
  const browser = s.cookiesFromBrowser ?? "";

  const picked = BROWSERS.some((b) => b.value === s.browser) ? s.browser : "chrome";
  const firstBrowser = SEALED(picked) ? "firefox" : picked;
  return (
    <>
      <h3 className="cp-set-h">{t("Signed-in sites")}</h3>
      <p className="cp-set-p">{t("Sites you've signed in to in NexusVL. Sign-ins are stored only on this computer. AI assistants can't see them, but when one has NexusVL download something, they're used just as when you download it yourself.")}</p>
      <div className="cp-group">
        {sites.map((x) => (
          <div className="cp-set-row cp-site" key={x.site}>
            <div className="who">
              <SiteIcon site={x.site} size={16} />
              <div>
                <b>
                  {tAny(x.name)}
                  <span className={`st${x.state !== "out" ? " on" : ""}`}>{siteState(x)}</span>
                </b>
                {siteNote(x) && <small>{siteNote(x)}</small>}
              </div>
            </div>
            {x.state === "out" ? (
              <Button variant="secondary" size="sm" className="cp-pill" onClick={() => openSiteLogin({ site: x.site })}>
                {t("Sign in")}
              </Button>
            ) : (
              <Button variant="ghost" size="sm" icon={<Icon icon={Logout01Icon} size={14} />} onClick={() => logout(x)}>
                {x.state === "verified" ? t("Clear") : t("Sign out")}
              </Button>
            )}
          </div>
        ))}
        <div className="cp-site-more">
          <Button variant="ghost" size="sm" icon={<Icon icon={Add01Icon} size={14} />} aria-expanded={other} onClick={() => setOther(!other)}>
            {t("Sign in to another site")}
          </Button>
        </div>
        <Collapse open={other}>
          <div className="cp-site-other">
            <TextField
              size="sm"
              aria-label={t("Site to sign in to")}
              placeholder={t("Address, e.g. https://www.example.com")}
              value={url}
              inputClassName="mono"
              onChange={(e) => setUrl(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && openOther()}
              error={url.trim() && !typed ? t("This doesn't look like a web address") : undefined}
            />
            <Button variant="secondary" size="sm" className="cp-pill" disabled={!typed} onClick={openOther}>
              {t("Open")}
            </Button>
          </div>
        </Collapse>
      </div>
      <div className="cp-group cp-group-next">
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("Also use sign-ins from your browser")}
            description={t(COOKIES_NOTE)}
            checked={!!browser}
            onChange={(e) => setSettings({ cookiesFromBrowser: e.target.checked ? firstBrowser : "" })}
          />
        </div>
        <Collapse open={!!browser}>
          <Row title={t("Browser to read from")} sub={browserHint(browser)}>
            <Select size="sm" aria-label={t("Browser to read from")} className="cp-set-select" value={browser || firstBrowser} onChange={(v) => setSettings({ cookiesFromBrowser: v })} options={BROWSERS} />
          </Row>
        </Collapse>
      </div>
    </>
  );
}



const PROXY_RE = /^(https?|socks5h?):\/\/[^\s/]+:\d+\/?$/i;

function Proxy({ s, open }: { s: Settings; open: boolean }) {
  const mode = s.proxyMode ?? "system";
  const [net, setNet] = useState<ProxyStatus | null>(null);
  useEffect(() => {
    if (open)
      invoke<ProxyStatus>("proxy_status")
        .then(setNet)
        .catch(() => setNet(null));
  }, [open, mode, s.proxyUrl]);
  const sys = net?.system;
  const sysAddr = sys?.https || sys?.http || (sys?.socks ? `socks5://${sys.socks}` : "");
  const sub =
    mode === "none"
      ? t("Connect directly, without a proxy")
      : mode === "manual"
        ? t("Use the address below")
        : !net
          ? t("Using system settings")
          : sys?.pac
            ? t("Using system settings: the system uses automatic proxy configuration (PAC), which NexusVL treats as a direct connection")
            : sysAddr
              ? t("Using system settings: {addr}", { addr: sysAddr })
              : t("Using system settings: no proxy is set");
  return (
    <>
      <Row title={t("Proxy")} sub={sub}>
        <Select
          size="sm"
          aria-label={t("Proxy")}
          className="cp-set-select wide"
          value={mode}
          onChange={(v) => setSettings({ proxyMode: v as Settings["proxyMode"] })}
          options={[
            { value: "system", label: t("Use system settings") },
            { value: "none", label: t("No proxy") },
            { value: "manual", label: t("Manual") },
          ]}
        />
      </Row>
      <Collapse open={mode === "manual"}>
        <div className="cp-set-fields">
          <LazyField
            k="proxyUrl"
            value={s.proxyUrl ?? ""}
            label={t("Proxy address")}
            placeholder={t("http://127.0.0.1:7890 or socks5://127.0.0.1:1080")}
            check={(v) => (v && !PROXY_RE.test(v) ? t("Use the form protocol://address:port, e.g. http://127.0.0.1:7890") : undefined)}
          />
        </div>
      </Collapse>
    </>
  );
}



function AboutNexusVL({ s }: { s: Settings }) {
  const st = useApp((x) => x.appUpdate);

  if (!st) return null;
  const v = st.latest ?? "";
  const failed = st.error && st.state !== "checking" && st.state !== "downloading" && st.state !== "installing";
  let sub: ReactNode;
  let action: ReactNode = null;
  const pill = (label: string, run: () => void, loading = false) => (
    <Button variant="secondary" size="sm" className="cp-pill" loading={loading} onClick={run}>
      {label}
    </Button>
  );
  if (st.state === "checking") {
    sub = t("Checking…§legacy-6b72c3d6");
    action = pill(t("Check for updates"), checkUpdate, true);
  } else if (st.state === "downloading") {
    sub = t("Downloading {version}", { version: v });
  } else if (st.state === "installing") {
    sub = t("Installing {version}…", { version: v });
  } else if (st.state === "ready") {
    sub = st.error?.step === "install" ? t("{version} is downloaded. The last install failed: {error}", { version: v, error: st.error.message }) : t("{version} is downloaded. Relaunch to use it", { version: v });
    action = pill(t("Relaunch"), requestRestart);
  } else if (st.blocked && st.blocked !== "unsupported" && st.state === "available") {
    sub = `${t("Version {version} is available", { version: v })} · ${blockedText(st.blocked)}`;
    action = pill(t("Open download page"), () => openRelease(v));
  } else if (st.state === "available") {
    sub = failed && st.error?.step !== "check" ? t("Version {version} is available · The last update failed: {error}", { version: v, error: st.error!.message }) : t("Version {version} is available", { version: v });
    action = pill(failed ? t("Try again") : t("Download and update"), () => void downloadUpdate());
  } else if (st.blocked) {

    sub = blockedText(st.blocked);
    action = pill(t("Open download page"), () => openRelease(null));
  } else {
    sub =
      st.error?.step === "check"
        ? t("Last check failed: {error}", { error: st.error.message })
        : st.lastCheck
          ? t("Up to date · Last checked {when}", { when: whenLabel(st.lastCheck) })
          : t("Not checked for updates yet");
    action = pill(t("Check for updates"), checkUpdate);
  }
  return (
    <>
      <h3 className="cp-set-h">{t("About NexusVL")}</h3>
      <div className="cp-group">
        <div className="cp-set-row">
          <div>
            <b>NexusVL {st.current}</b>
            <small>{sub}</small>
            {st.state === "downloading" && (
              <div className="cp-tprog">
                <ProgressBar p={st.progress ?? 0} indeterminate={st.progress == null} tick={250} label={t("Downloading the new version")} />
                <span className="num">{st.progress != null ? `${Math.round(st.progress * 100)}%` : ""}</span>
              </div>
            )}
          </div>
          {action ?? <span />}
        </div>
        {st.blocked !== "unsupported" && st.blocked !== "test" && (
          <div className="cp-set-sw">
            <Switch
              placement="end"
              label={t("Update NexusVL automatically")}
              description={
                st.kind === "deb"
                  ? t("Downloads new versions in the background. Click “Relaunch” to install (you'll be asked for your password). Only contacts GitHub to check the version and sends no personal information")
                  : t("Downloads new versions in the background, so the next time you open NexusVL it's up to date. Only contacts GitHub to check the version and sends no personal information")
              }
              checked={s.appAutoUpdate ?? true}
              onChange={(e) => {
                const on = e.target.checked;

                void setSettings({ appAutoUpdate: on }).then(() => {
                  if (on && st.state === "available" && !st.blocked) void checkUpdate();
                });
              }}
            />
          </div>
        )}
      </div>
    </>
  );
}



const DEP_NAME: Record<string, string> = { ffmpeg: "ffmpeg", aria2: "aria2", deno: "deno", python: "Python" };


function shortVersion(v?: string | null): string {
  const m = (v ?? "").match(/\d+(\.\d+)+/);
  return m ? m[0] : (v ?? "");
}

function Engines({ s, open }: { s: Settings; open: boolean }) {
  const deps = useApp((st) => st.deps);

  const [eng, setEng] = useState<EngineStatus | null | undefined>(undefined);
  const [checking, setChecking] = useState(false);
  const loadEng = () =>
    invoke<EngineStatus>("engine_status")
      .then(setEng)
      .catch(() => setEng(null));
  useEffect(() => {
    if (open) loadEng();
  }, [open]);
  const yt = deps?.find((d) => d.key === "ytdlp");
  const version = eng?.version ?? yt?.version;
  const custom = eng?.source === "custom";
  const sub = !version
    ? deps
      ? t("Download components not found. Reinstalling NexusVL fixes this")
      : t("Checking…§legacy-6b72c3d6")
    : custom
      ? t("Using the yt-dlp set in your settings, which doesn't update automatically")
      : eng?.checking
        ? t("Checking for updates…")
        : eng?.latest && eng.latest !== version
          ? t("New version available: {version}", { version: eng.latest })
          : eng?.lastError
            ? t("Last check failed: {error}", { error: eng.lastError })
            : eng?.lastCheck
              ? t("Up to date · Last checked {when}", { when: whenLabel(eng.lastCheck) })
              : t("When sites change, a newer download engine is needed to read their videos");
  const check = () => {
    setChecking(true);
    invoke<EngineReport>("engine_update")
      .then((r) => {
        if (r.result === "updated") notify(t("Download engine updated to {version}", { version: r.active ?? r.latest ?? "" }), t("New downloads will use the new version"));
        else if (r.result === "latest") notify(t("Already up to date"), `yt-dlp ${r.current ?? version ?? ""}`);
        else notify(r.result === "skipped" ? t("Didn't check this time") : t("Not updated"), r.message);
      })
      .catch((e) => notify(t("Couldn't check"), errText(e)))
      .finally(() => {
        setChecking(false);
        loadEng();
        loadDeps();
      });
  };

  const js = deps?.find((d) => d.key === "deno");
  const jsKind = eng?.jsRuntime?.kind ?? "deno";
  const others = (deps ?? []).filter((d) => d.key !== "ytdlp" && d.key !== "whisper" && d.key !== "deno");
  return (
    <>
      <Row title={`yt-dlp${version ? ` ${version}` : ""}`} sub={sub}>
        {eng !== null && !custom && (
          <Button variant="secondary" size="sm" className="cp-pill" loading={checking || !!eng?.checking} onClick={check}>
            {t("Check for updates")}
          </Button>
        )}
      </Row>
      <div className="cp-set-sw">
        <Switch
          placement="end"
          label={t("Update the download engine automatically")}
          description={t("After sites change, older versions can't read videos. Checks once a day, switches only after verifying the official signature, and goes back to the old version if the new one has problems")}
          checked={s.autoUpdate ?? true}
          onChange={(e) => setSettings({ autoUpdate: e.target.checked })}
        />
      </div>
      {(js || others.length > 0) && (
        <div className="cp-engines">
          {js && (
            <span data-bad={!js.ok || undefined}>
              {jsKind} {js.ok ? shortVersion(js.version) : t("Not found")}
              <small>{js.ok ? t("Used for YouTube") : t("YouTube may not work")}</small>
            </span>
          )}
          {others.map((d) => (
            <span key={d.key} data-bad={!d.ok || undefined}>
              {DEP_NAME[d.key] ?? d.key} {d.ok ? shortVersion(d.version) : t("Not found")}
            </span>
          ))}
        </div>
      )}
    </>
  );
}



function Whisper() {
  const { state, model, task } = useWhisper();
  const m = modelInfo(model);
  const sub =
    state === "checking"
      ? t("Checking…§legacy-6b72c3d6")
      : state === "ready"
        ? t("Ready · Runs on this computer, nothing is uploaded")
        : state === "need_model"
          ? t("“{name}” model not downloaded yet · {size}", { name: m.label, size: m.model })
          : state === "installing"
            ? task?.note || t("Preparing…")
            : t("Creates subtitles for videos that don't have them · {size} to download", { size: m.full });
  return (
    <div className="cp-set-row">
      <div>
        <b>{t("Speech to text")}</b>
        <small>{sub}</small>
        {state === "installing" && (
          <div className="cp-tprog">
            <ProgressBar p={(task?.pct ?? 0) / 100} indeterminate={!task || task.pct <= 0} tick={900} label={t("Installing speech recognition")} />
            <span className="num">{etaText(task?.eta) || `${Math.round(task?.pct ?? 0)}%`}</span>
          </div>
        )}
      </div>
      <div className="acts">
        <Select
          size="sm"
          aria-label={t("Recognition model")}
          className="cp-set-select"
          value={model}
          disabled={state === "installing"}
          onChange={(v) => setSettings({ whisperModel: v })}
          options={WHISPER_MODELS.map((x) => ({ value: x.value, label: x.label, description: x.model }))}
        />
        {(state === "need_model" || state === "need_install") && (
          <Button variant="secondary" size="sm" className="cp-pill" onClick={installWhisper}>
            {state === "need_model" ? t("Download") : t("Install§legacy-e8f88f51")}
          </Button>
        )}
      </div>
    </div>
  );
}




const LLM_PRESETS: { id: string; name: string; url: string; model: string; placeholder: string; local?: boolean }[] = [
  { id: "deepseek", name: "DeepSeek", url: "https://api.deepseek.com", model: "deepseek-flash", placeholder: "deepseek-flash" },
  { id: "openai", name: "OpenAI", url: "https://api.openai.com/v1", model: "gpt-5-mini", placeholder: "gpt-5-mini" },
  { id: "openrouter", name: "OpenRouter", url: "https://openrouter.ai/api/v1", model: "deepseek/deepseek-v4.1-flash", placeholder: "deepseek/deepseek-v4.1-flash" },
  { id: "gemini", name: "Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "", placeholder: "gemini-…-flash" },
  { id: "ollama", name: "Ollama", url: "http://localhost:11434/v1", model: "", placeholder: "qwen2.5:7b", local: true },
  { id: "lmstudio", name: "LM Studio", url: "http://localhost:1234/v1", model: "", placeholder: "google/gemma-4-e4b", local: true },
];
const presetOf = (url: string) => LLM_PRESETS.find((p) => url.trim().replace(/\/+$/, "") === p.url) ?? null;

const plainRemote = (url: string) => {
  try {
    const u = new URL(url.trim());
    const h = u.hostname.replace(/^\[|\]$/g, "");
    return u.protocol === "http:" && !(h === "localhost" || h.endsWith(".localhost") || /^127\./.test(h) || h === "::1");
  } catch {
    return false;
  }
};

type LlmTest = { st: "idle" | "run" } | { st: "ok"; ms: number; vision: boolean } | { st: "err"; msg: string };

function AiModel({ s, open }: { s: Settings; open: boolean }) {
  const [fields, setFields] = useState(false);
  const [test, setTest] = useState<LlmTest>({ st: "idle" });
  const preset = presetOf(s.llmBaseUrl);
  const set = !!(s.llmBaseUrl && s.llmModel);
  const plain = plainRemote(s.llmBaseUrl);

  useEffect(() => {
    if (!open || takeSettingsAt() !== "ai") return;
    setFields(true);
    requestAnimationFrame(() => document.getElementById("set-ai")?.scrollIntoView({ block: "start" }));
  }, [open]);

  useEffect(() => setTest({ st: "idle" }), [s.llmBaseUrl, s.llmModel, s.llmKeyHint]);

  const vision = s.llmVision === "yes" ? t("Reads images") : s.llmVision === "no" ? t("Can't read images") : "";
  const sub = set
    ? [preset?.name ?? bare(s.llmBaseUrl).slice(0, 40), s.llmModel, vision].filter(Boolean).join(" · ")
    : t("Use your own model service and key, for subtitle translation and organizing your library");

  const runTest = () => {
    setTest({ st: "run" });
    invoke<{ ms: number; vision: boolean }>("llm_test")
      .then((r) => setTest({ st: "ok", ms: r.ms, vision: r.vision }))
      .catch((e) => setTest({ st: "err", msg: errText(e) }));
  };

  return (
    <>
      <Row title={t("Model service")} sub={sub}>
        <div className="acts">
          <Select
            size="sm"
            aria-label={t("Model service")}
            className="cp-set-select"
            value={preset?.id ?? (s.llmBaseUrl ? "custom" : "")}
            placeholder={t("Choose…")}
            onChange={(v) => {
              setFields(true);
              const p = LLM_PRESETS.find((x) => x.id === v);
              if (p) setSettings({ llmBaseUrl: p.url, llmModel: p.model || (presetOf(s.llmBaseUrl)?.id === p.id ? s.llmModel : "") });
            }}
            options={[...LLM_PRESETS.map((p) => ({ value: p.id, label: p.name, description: p.local ? t("Runs on this computer§legacy-1aa49d04") : undefined })), { value: "custom", label: t("Other (enter it yourself)") }]}
          />
          <Button variant="secondary" size="sm" className="cp-pill" aria-expanded={fields} onClick={() => setFields(!fields)}>
            {fields ? t("Hide") : set ? t("Edit") : t("Set up")}
          </Button>
        </div>
      </Row>
      <Collapse open={fields}>
        <div className="cp-set-fields">
          <LazyField k="llmBaseUrl" value={s.llmBaseUrl} label={t("API URL")} placeholder="https://api.deepseek.com" />
          <LazyField k="llmModel" value={s.llmModel} label={t("Model")} placeholder={preset?.placeholder ?? "deepseek-flash"} />
          <KeyField hint={s.llmKeyHint ?? ""} local={!!preset?.local} />
          <div className="cp-set-test">
            <Button variant="secondary" size="sm" className="cp-pill" disabled={!set || test.st === "run"} onClick={runTest}>
              {test.st === "run" ? t("Testing…§legacy-c8f30600") : t("Test connection")}
            </Button>
            <span className="cp-set-test-r" data-tone={test.st === "err" ? "err" : test.st === "idle" && plain ? "warn" : undefined} aria-live="polite">
              {test.st === "ok"
                ? test.vision
                  ? t("Connected · {s} s · reads images", { s: (test.ms / 1000).toFixed(1) })
                  : t("Connected · {s} s · can't read images, so organizing uses text only", { s: (test.ms / 1000).toFixed(1) })
                : test.st === "err"
                  ? test.msg
                  : plain
                    ? t("This address isn't encrypted (http): others on the network can see your key and what's sent")
                    : t("Your key stays on this computer and is only sent to the address above")}
            </span>
          </div>
        </div>
      </Collapse>
    </>
  );
}


type TtsTest = { st: "idle" | "run" | "play" } | { st: "err"; msg: string };

function Tts({ s }: { s: Settings }) {
  const [test, setTest] = useState<TtsTest>({ st: "idle" });
  const provider = s.ttsProvider ?? "";
  const fish = provider === "fish";

  const runTest = () => {
    setTest({ st: "run" });
    invoke<{ audio: string; contentType: string }>("tts_test")
      .then((r) => {
        const audio = new Audio(`data:${r.contentType};base64,${r.audio}`);
        setTest({ st: "play" });
        audio.onended = () => setTest({ st: "idle" });
        audio.onerror = () => setTest({ st: "err", msg: t("Couldn't play the sample") });
        void audio.play().catch(() => setTest({ st: "err", msg: t("Couldn't play the sample") }));
      })
      .catch((e) => setTest({ st: "err", msg: errText(e) }));
  };

  return (
    <>
      <Row title={t("Speech provider")} sub={fish ? t("Fish Audio — natural voices via API") : t("Read text aloud with a cloud voice service")}>
        <div className="acts">
          <Select
            size="sm"
            aria-label={t("Speech provider")}
            className="cp-set-select"
            value={provider}
            onChange={(v) => setSettings({ ttsProvider: v })}
            options={[
              { value: "", label: t("Off") },
              { value: "fish", label: "Fish Audio" },
            ]}
          />
          {fish && (
            <Button variant="secondary" size="sm" className="cp-pill" disabled={!s.ttsApiKey && !s.ttsKeyHint || test.st === "run" || test.st === "play"} onClick={runTest}>
              {test.st === "run" || test.st === "play" ? t("Testing…§legacy-c8f30600") : t("Test")}
            </Button>
          )}
        </div>
      </Row>
      {fish && (
        <Collapse open>
          <div className="cp-set-fields">
            <LazyField k="ttsVoice" value={s.ttsVoice ?? ""} label={t("Voice ID (optional)")} placeholder="reference_id from fish.audio" />
            <KeyField hint={s.ttsKeyHint ?? ""} local={false} field="ttsApiKey" hintField="ttsKeyHint" />
            {test.st === "err" && <div className="cp-set-test-r" data-tone="err" aria-live="polite">{test.msg}</div>}
          </div>
        </Collapse>
      )}
    </>
  );
}

function KeyField({ hint, local, field = "llmApiKey", hintField = "llmKeyHint" }: { hint: string; local: boolean; field?: "llmApiKey" | "ttsApiKey"; hintField?: "llmKeyHint" | "ttsKeyHint" }) {
  const [v, setV] = useState("");
  const save = () => {
    const val = v.trim();
    if (!val) return;
    setSettings({ [field]: val } as Partial<Settings>);
    setV("");
  };
  return (
    <div className="cp-set-key">
      <TextField
        size="sm"
        label={local ? t("Key (optional for local services)") : t("Key")}
        placeholder={hint ? t("Set ({hint}). Enter a new one to replace it", { hint }) : "sk-…"}
        type="password"
        value={v}
        inputClassName="mono"
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => setV(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => e.key === "Enter" && save()}
      />
      {hint && (
        <Button variant="ghost" size="sm" onClick={() => setSettings({ [field]: "" } as Partial<Settings>)}>
          {t("Clear")}
        </Button>
      )}
    </div>
  );
}


function LazyField({
  k,
  value,
  label,
  placeholder,
  type,
  check,
}: {
  k: "llmBaseUrl" | "llmModel" | "proxyUrl" | "wangpRoot" | "wangpModel" | "recorderBin" | "recorderImportDir" | "ttsVoice";
  value: string;
  label: string;
  placeholder?: string;
  type?: string;
  check?: (v: string) => string | undefined;
}) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const err = check?.(v.trim());
  const save = () => {
    const val = v.trim();
    if (!err && val !== value) setSettings({ [k]: val } as Partial<Settings>);
  };
  return (
    <TextField
      size="sm"
      label={label}
      placeholder={placeholder}
      type={type}
      value={v}
      error={err}
      inputClassName="mono"
      spellCheck={false}
      autoComplete="off"
      onChange={(e) => setV(e.target.value)}
      onBlur={save}
      onKeyDown={(e) => e.key === "Enter" && save()}
    />
  );
}





type WanTest = { st: "idle" | "run" } | { st: "ok"; ms: number; tools: number } | { st: "err"; msg: string };

const WAN_DEFAULT_ROOT = "";
const WAN_DEFAULT_MODEL = "t2v_1.3B";

function WanGP({ s, open }: { s: Settings; open: boolean }) {
  const [test, setTest] = useState<WanTest>({ st: "idle" });
  const root = s.wangpRoot?.trim() || WAN_DEFAULT_ROOT;
  const model = s.wangpModel?.trim() || WAN_DEFAULT_MODEL;

  useEffect(() => setTest({ st: "idle" }), [s.wangpRoot, s.wangpModel]);
  useEffect(() => {
    if (open) setTest({ st: "idle" });
  }, [open]);

  const runTest = () => {
    setTest({ st: "run" });

    invoke<{ ok?: boolean; ms: number; tools: number }>("wangp_test", { root, model })
      .then((r) => setTest({ st: "ok", ms: r.ms, tools: Number(r.tools) || 0 }))
      .catch((e) => setTest({ st: "err", msg: errText(e) }));
  };

  return (
    <>
      <div className="cp-set-sw">
        <Switch
          placement="end"
          label={t("Allow WanGP local video generation")}
          description={t("AI can generate video locally through WanGP (WAN bridge, agent_generate_video), no cloud service. Requires consent to WanGP Community License 2.0 — see THIRD_PARTY_NOTICES.md")}
          checked={s.wangpOn ?? false}
          onChange={(e) => setSettings({ wangpOn: e.target.checked })}
        />
      </div>
      <div className="cp-set-fields">
        <LazyField
          k="wangpRoot"
          value={s.wangpRoot ?? ""}
          label={t("WAN2 folder")}
          placeholder={WAN_DEFAULT_ROOT}
        />
        <LazyField
          k="wangpModel"
          value={s.wangpModel ?? ""}
          label={t("Model")}
          placeholder={WAN_DEFAULT_MODEL}
        />
        <div className="cp-set-test">
          <Button variant="secondary" size="sm" className="cp-pill" disabled={test.st === "run" || !root} onClick={runTest}>
            {test.st === "run" ? t("Testing…§legacy-c8f30600") : t("Test connection")}
          </Button>
          <span className="cp-set-test-r" data-tone={test.st === "err" ? "err" : undefined} aria-live="polite">
            {test.st === "ok"
              ? t("Connected · {s} s · {n} tools", { s: (test.ms / 1000).toFixed(1), n: test.tools })
              : test.st === "err"
                ? test.msg
                : t("Generates videos on this computer with WanGP, no cloud service needed")}
          </span>
        </div>
      </div>
    </>
  );
}


/// Screen recording through the external Capptivo app (experimental `recorderEnabled`).
/// Capptivo is user-installed (never bundled): the fields point NexusVL at its binary
/// and its recordings folder; the egress note discloses that the sidecar app does its
/// own network activity (updates, model downloads) which NexusVL neither bundles nor proxies.
function Recording({ s }: { s: Settings }) {
  return (
    <>
      <div className="cp-set-sw">
        <Switch
          placement="end"
          label={t("Record the screen with Capptivo")}
          description={t("Adds a Record page: open Capptivo, record the screen, then import the videos into your Library")}
          checked={s.recorderEnabled ?? false}
          onChange={(e) => setSettings({ recorderEnabled: e.target.checked })}
        />
      </div>
      <div className="cp-set-fields">
        <LazyField
          k="recorderBin"
          value={s.recorderBin ?? ""}
          label={t("Capptivo binary")}
          placeholder={t("capptivo (looked up on PATH)")}
        />
        <LazyField
          k="recorderImportDir"
          value={s.recorderImportDir ?? ""}
          label={t("Recordings folder")}
          placeholder={t("Capptivo's recordings folder — new videos are imported automatically")}
        />
        <div className="cp-gen-meta">
          {t("Capptivo is a separate app you install yourself. When it runs, it may send its own data (update checks, model downloads). NexusVL doesn't bundle or proxy that traffic — see THIRD_PARTY_NOTICES.md")}
        </div>
      </div>
    </>
  );
}
