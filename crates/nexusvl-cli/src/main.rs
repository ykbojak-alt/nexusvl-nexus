//! `nexusvl`. 
//!
//! nexusvl mcp --stdio MCP Server, Claude Desktop / Cursor / Pi Agent 
//! nexusvl native-host Native Messaging ()
//! nexusvl install-native-host Chromium ()
//! nexusvl probe <> : , , ; 
//! nexusvl download <> [] (, )
//! nexusvl download <> --sample <MB> MB, ffprobe (, , )
//! nexusvl update [--force] (yt-dlp), , , 
//! nexusvl engine [--health] , ; --health 
//! nexusvl query [] 
//! nexusvl status 
//!
//! probe, download, update, engine `--json` JSON. 
//! : 0 ; 1 (JSON `code`); 2 ; 3 , `--items`. 

use anyhow::Result;
use nexusvl_core::api::Client;
use nexusvl_core::errors::{self, Failure};
use nexusvl_core::mcp::{Backend, CallFut};
use nexusvl_core::tools::Toolbox;
use nexusvl_core::tr;
use nexusvl_core::{Core, Options, Paths, Settings};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const OK: i32 = 0;
const FAILED: i32 = 1;
const USAGE: i32 = 2;
const CHOOSE: i32 = 3;

fn paths() -> Result<Paths> {
    match std::env::var_os("CAPTAE_HOME") {
        Some(h) => Ok(Paths::portable(&PathBuf::from(h))),
        None => Paths::default_for_user(),
    }
}

fn sidecar_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| nexusvl_core::tools::sidecar_dir_of(&p))
}

async fn local_core(p: Paths) -> Result<Core> {
    Core::open(Options { paths: p, sidecar_dir: sidecar_dir(), restore: false }).await
}

/// HTTP (: , JS , ). 
fn local_tools(p: &Paths) -> (Settings, Toolbox, nexusvl_core::net::HttpClient) {
    let s = Settings::load(&p.settings());
    let tools = Toolbox::from_settings(&s, sidecar_dir(), Some(p.data.clone()));
    let http = nexusvl_core::net::build_client(&s);
    (s, tools, http)
}

struct Remote(Client, Paths);
impl Backend for Remote {
    fn call(&self, client: String, name: String, args: Value) -> CallFut {
        let c = self.0.clone();
        Box::pin(async move { c.call(&client, &name, args).await })
    }
    fn settings(&self) -> Settings {
        Settings::load(&self.1.settings())
    }
}

struct Local(Core);
impl Backend for Local {
    fn call(&self, client: String, name: String, args: Value) -> CallFut {
        let c = self.0.clone();
        Box::pin(async move { nexusvl_core::agent::call(&c, &client, &name, args).await })
    }
    fn settings(&self) -> Settings {
        self.0.reload_settings();
        self.0.settings()
    }
}

/// ; Core. 
struct Auto {
    paths: Paths,
    local: Arc<tokio::sync::OnceCell<Core>>,
}
impl Backend for Auto {
    fn call(&self, client: String, name: String, args: Value) -> CallFut {
        let paths = self.paths.clone();
        let cell = self.local.clone();
        Box::pin(async move {
            if let Some(c) = Client::connect(&paths.control()).await {
                return c.call(&client, &name, args).await;
            }
            let core = cell.get_or_try_init(|| local_core(paths.clone())).await?.clone();
            nexusvl_core::agent::call(&core, &client, &name, args).await
        })
    }
    fn settings(&self) -> Settings {
        Settings::load(&self.paths.settings())
    }
}

// ------------------------------------------------------------------ Arguments

/// Wrong usage (exit code 2).
#[derive(Debug)]
struct Usage(String);
impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Usage {}

fn usage(s: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Usage(s.into()))
}

fn arg_val(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned())
}

fn has(args: &[String], k: &str) -> bool {
    args.iter().any(|a| a == k)
}

/// `--header 'Referer: https://...'`,. 
fn headers(args: &[String]) -> Result<BTreeMap<String, String>> {
    let mut h = BTreeMap::new();
    for (i, a) in args.iter().enumerate() {
        if a == "--header" {
            let v = args.get(i + 1).ok_or_else(|| usage(tr!("--header must be followed by 'Name: value'")))?;
            let (k, v) = v.split_once(':').ok_or_else(|| usage(tr!("--header takes the form 'Name: value'")))?;
            h.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    Ok(h)
}

/// The link after the first argument; not looking like a link counts as wrong usage.
fn url_arg(args: &[String], help: &str) -> Result<String> {
    let u = args.get(1).filter(|a| !a.starts_with("--")).ok_or_else(|| usage(help))?;
    if nexusvl_core::detect::detect(u).is_none() {
        return Err(usage(format!("{}\n{help}", tr!("“{url}” doesn't look like a full link (it should start with http:// or https://)", url = u))));
    }
    Ok(u.clone())
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string(v).unwrap_or_default());
}

/// `{"ok":..., "url":..., "ms":...}` `rest`. 
fn with_head(ok: bool, url: &str, ms: u128, rest: Value) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("ok".into(), json!(ok));
    m.insert("url".into(), json!(url));
    m.insert("ms".into(), json!(ms));
    if let Value::Object(o) = rest {
        m.extend(o);
    }
    Value::Object(m)
}

fn fail_json(url: &str, ms: u128, f: &Failure) -> Value {
    with_head(false, url, ms, json!({"code": f.code, "fail": f.to_json()}))
}

fn print_fail(f: &Failure) {
    eprintln!("{}", tr!("Failed ({code}): {message}", code = f.code, message = f.message));
    if !f.raw.is_empty() && f.raw != f.message {
        eprintln!("{}", tr!("Original error:\n{raw}", raw = f.raw));
    }
    eprintln!("{}", tr!("Next step: {next}", next = f.code.cli_hint()));
}

fn secs(d: Option<f64>) -> String {
    d.map(nexusvl_core::util::clock).filter(|s| !s.is_empty()).unwrap_or_else(|| "?".into())
}

fn mb(b: Option<u64>) -> String {
    b.map(|b| format!("{} MB", nexusvl_core::i18n::decimal(b as f64 / 1e6, 1))).unwrap_or_else(|| tr!("unknown size"))
}

/// (engine, status )
fn on_off(on: bool) -> String {
    if on {
        tr!("on§setting state in CLI output")
    } else {
        tr!("off§setting state in CLI output")
    }
}

// ------------------------------------------------------------------ Commands

fn help_probe() -> String {
    tr!("Usage: nexusvl probe <url> [--json] [--header 'Name: value']")
}

fn help_download() -> String {
    tr!("Usage: nexusvl download <url> [--audio] [--format MP4] [--resolution 1080p] [--preset name] [--out dir] [--items 1,3|all] [--json]\n       nexusvl download <url> --record-live [--max-minutes N] [--out dir] [--json]\n       nexusvl download <url> --sample <MB> [--out dir] [--header 'Name: value'] [--json]\n\n--record-live: if the stream is live, record from now on. --max-minutes N: record at most N minutes (decimals are OK), then stop and save automatically;\nwithout it, recording goes on until you press Ctrl-C once to stop and save (what was recorded becomes a playable file in your library). Press it again to quit right away")
}

async fn probe(args: &[String]) -> Result<i32> {
    let url = url_arg(args, &help_probe())?;
    let hs = headers(args)?;
    let json = has(args, "--json");
    let p = paths()?;
    p.ensure()?;
    let (_, tools, http) = local_tools(&p);
    let t0 = Instant::now();
    let r = nexusvl_core::probe::probe(&tools, &http, &url, &hs).await;
    let ms = t0.elapsed().as_millis();
    let info = match r {
        Ok(i) => i,
        Err(e) => {
            let f = errors::from_anyhow(&e, &url);
            if json {
                print_json(&fail_json(&url, ms, &f));
            } else {
                print_fail(&f);
            }
            return Ok(FAILED);
        }
    };
    if json {
        print_json(&with_head(true, &url, ms, serde_json::to_value(&info)?));
        return Ok(OK);
    }
    println!("{}", info.title.clone().unwrap_or_else(|| tr!("(no title)")));
    if info.choose {
        println!("{}", tr!("There are {n} videos here:", n = info.entries.len()));
        for e in &info.entries {
            println!("  {:>3}. {}  {}", e.n, e.title, secs(e.dur));
        }
        println!("{}", tr!("To download some of them: nexusvl download {url} --items 1,2 (or --items all)", url = url));
        return Ok(OK);
    }
    println!("{}", tr!("Type: {kind}  Duration: {dur}  Source: {site}", kind = info.kind, dur = secs(info.duration), site = info.site.as_deref().unwrap_or("-")));
    for q in &info.qualities {
        println!("  {:<10} {}", q.label, mb(q.bytes));
    }
    if let Some(s) = info.size {
        println!("  {}", tr!("File size {size}", size = mb(Some(s))));
    }
    if let Some(pl) = &info.playlist {
        println!("{}", tr!("This video is part of a playlist (whole playlist: {url})", url = pl.url));
    }
    eprintln!("{}", tr!("Took {sec} s", sec = nexusvl_core::i18n::decimal(ms as f64 / 1000.0, 1)));
    Ok(OK)
}

async fn sample(args: &[String], url: String, mb_s: String) -> Result<i32> {
    let mbs: f64 = mb_s.parse().ok().filter(|x: &f64| x.is_finite() && *x > 0.0).ok_or_else(|| usage(tr!("--sample needs the number of MB to download, for example --sample 5")))?;
    let hs = headers(args)?;
    let json = has(args, "--json");
    let p = paths()?;
    p.ensure()?;
    let (_, tools, http) = local_tools(&p);
    let dir = arg_val(args, "--out").map(PathBuf::from).unwrap_or_else(|| p.data.join("samples"));
    let o = nexusvl_core::sample::Opts { url: url.clone(), mb: mbs, dir, headers: hs };
    let t0 = Instant::now();
    let r = nexusvl_core::sample::run(&tools, &http, &o).await;
    let ms = t0.elapsed().as_millis();
    match r {
        Ok(s) => {
            if json {
                print_json(&with_head(true, &url, ms, serde_json::to_value(&s)?));
            } else {
                for n in &s.notes {
                    eprintln!("· {n}");
                }
                let m = &s.media;
                println!("{}", s.path.display());
                println!(
                    "{}",
                    tr!("{bytes} bytes ({method}), ffprobe: {kind} {format} {dur} {size}{codecs}, took {sec} s",
                        bytes = s.bytes,
                        method = s.method,
                        kind = m.kind,
                        format = m.format,
                        dur = secs(m.duration),
                        size = m.width.zip(m.height).map(|(w, h)| format!("{w}×{h} ")).unwrap_or_default(),
                        codecs = [m.vcodec.clone(), m.acodec.clone()].into_iter().flatten().collect::<Vec<_>>().join("/"),
                        sec = nexusvl_core::i18n::decimal(ms as f64 / 1000.0, 1)
                    )
                );
            }
            Ok(OK)
        }
        Err(f) => {
            if json {
                print_json(&fail_json(&url, ms, &f));
            } else {
                print_fail(&f);
            }
            Ok(FAILED)
        }
    }
}

async fn download(args: &[String]) -> Result<i32> {
    let url = url_arg(args, &help_download())?;
    if has(args, "--sample") {
        let v = arg_val(args, "--sample").ok_or_else(|| usage(tr!("--sample needs the number of MB to download, for example --sample 5")))?;
        return sample(args, url, v).await;
    }
    let json = has(args, "--json");
    let live = has(args, "--record-live");
    let mut a = json!({"url": url, "audio_only": has(args, "--audio"), "record_live": live});
    for (flag, key) in [("--format", "format"), ("--resolution", "resolution"), ("--preset", "preset"), ("--out", "output_dir"), ("--items", "items")] {
        if let Some(v) = arg_val(args, flag) {
            a[key] = json!(v);
        }
    }
    let mut max: Option<f64> = None;
 // : Ctrl-C( AI 10 180 , agent::live_limit)
    if has(args, "--max-minutes") {
        if !live {
            return Err(usage(tr!("--max-minutes only works with --record-live (the most minutes to record a live stream)")));
        }
        let v = arg_val(args, "--max-minutes").ok_or_else(|| usage(tr!("--max-minutes needs a number of minutes, for example --max-minutes 30")))?;
        let m: f64 = v.trim().parse().ok().filter(|m: &f64| m.is_finite() && *m > 0.0).ok_or_else(|| usage(tr!("--max-minutes needs a number of minutes greater than 0, for example --max-minutes 30 (decimals are OK)")))?;
        a["max_minutes"] = json!(m);
        max = Some(m);
    }
    let paths = paths()?;
    let b = Auto { paths: paths.clone(), local: Default::default() };
    if live {
 // Ctrl-C: ""( on_signals)
        let before = match Client::connect(&paths.control()).await {
            Some(c) => c.jobs().await.ok().and_then(|v| v.as_array().map(|a| a.iter().filter_map(|j| j["id"].as_u64()).collect())).unwrap_or_default(),
            None => vec![],
        };
        let _ = SAVER.set(Saver { paths: paths.clone(), local: b.local.clone(), before, url: nexusvl_core::detect::canonical(&url) });
    }
    if !json {
        eprintln!(
            "{}",
            match (live, max) {
                (true, Some(m)) => tr!("Recording the live stream for up to {n} minutes, then stopping and saving automatically (press Ctrl-C to stop and save sooner)…", n = if m.fract() == 0.0 { format!("{m:.0}") } else { format!("{m}") }),
                (true, None) => tr!("Recording the live stream. Press Ctrl-C to stop and save…"),
                _ => tr!("Downloading…"),
            }
        );
    }
    let t0 = Instant::now();
    let r = b.call(nexusvl_core::agent::CLI_CLIENT.into(), "download".into(), a).await;
    let ms = t0.elapsed().as_millis();
 // : (JSON path, )
    if let (true, false, Ok(v)) = (live, json, &r) {
        if let Some(p) = v["path"].as_str() {
            let rec = &v["recording"];
 // , : full(). ()"": 
 let full = rec["full"].as_bool().unwrap_or_else(|| rec["note"].as_str().is_some_and(|n| n.starts_with("Full")));
            let how = if CTRL_C_SAVED.load(std::sync::atomic::Ordering::SeqCst) {
                tr!("stopped with Ctrl-C")
            } else if full {
                rec["note"].as_str().unwrap_or_default().to_string()
            } else {
                tr!("the live stream ended, or someone clicked “Stop and save” in NexusVL")
            };
            let done = match rec["seconds"].as_f64() {
                Some(s) => tr!("The recording has been processed and added to your library: {path} ({how}, length {len})", path = p, how = how, len = nexusvl_core::util::clock(s)),
                None => tr!("The recording has been processed and added to your library: {path} ({how})", path = p, how = how),
            };
            eprintln!("{done}");
        }
    }
    match r {
        Ok(v) if v["status"] == "choose" => {
            if json {
                print_json(&with_head(false, &url, ms, v));
            } else {
                println!("{}", v["message"].as_str().unwrap_or(""));
                for e in v["entries"].as_array().into_iter().flatten() {
                    println!("  {:>3}. {}  {}", e["n"], e["title"].as_str().unwrap_or(""), secs(e["dur"].as_f64()));
                }
                println!("{}", tr!("Run it again with --items, for example: nexusvl download {url} --items 1,2 (or --items all)", url = url));
            }
            Ok(CHOOSE)
        }
        Ok(v) => {
            let failed = v["failed"].as_u64().unwrap_or(0);
            if json {
                print_json(&with_head(failed == 0, &url, ms, v));
            } else {
                println!("{}", serde_json::to_string_pretty(&v)?);
            }
            Ok(if failed == 0 { OK } else { FAILED })
        }
        Err(e) => {
            let v = nexusvl_core::agent::error_json(&e);
            if json {
                print_json(&with_head(false, &url, ms, v));
            } else {
                match errors::failure_in(&e) {
                    Some(f) => print_fail(f),
                    None => eprintln!("{}", tr!("Download failed: {err}", err = format!("{e:#}"))),
                }
            }
            Ok(FAILED)
        }
    }
}

async fn update(args: &[String]) -> Result<i32> {
    use nexusvl_core::updater::{check, How};
    let p = paths()?;
    p.ensure()?;
    let (_, tools, http) = local_tools(&p);
    let how = if has(args, "--force") { How::Reinstall } else { How::Manual };
    if !has(args, "--json") {
        eprintln!("{}", tr!("Checking for a new version of the download engine (yt-dlp)…"));
    }
    let r = check(&tools, &http, &p.data, how).await;
    if has(args, "--json") {
        print_json(&serde_json::to_value(&r)?);
    } else {
        for s in &r.steps {
            eprintln!("· {s}");
        }
        println!("{}", r.message);
    }
    Ok(if matches!(r.result, "updated" | "latest" | "skipped") { OK } else { FAILED })
}

async fn engine(args: &[String]) -> Result<i32> {
    let p = paths()?;
    p.ensure()?;
    let (s, tools, _) = local_tools(&p);
    if has(args, "--health") {
        let back = nexusvl_core::updater::health_check(&tools, &p.data).await;
        eprintln!("{}", if back { tr!("The new version in use had a problem and was rolled back to the previous version") } else { tr!("Health check done, no need to roll back") });
    }
    let v = nexusvl_core::updater::status(&tools, &p.data, s.auto_update).await;
    if has(args, "--json") {
        print_json(&v);
        return Ok(OK);
    }
    let st = |k: &str| v[k].as_str().map(str::to_string).unwrap_or_else(|| "-".into());
 println!("{}", tr!("yt-dlp {version}({source}) {path}", version = st("version"), source = st("source"), path = st("path")));
    println!(
        "{}",
        tr!("Bundled: {bundled}  Auto-update: {auto}  Auto-updated version in use: {active}  Previous: {previous}",
            bundled = st("bundled"),
            auto = on_off(s.auto_update),
            active = st("active"),
            previous = st("previous")
        )
    );
    println!("{}", tr!("Last checked: {when}", when = v["lastCheck"].as_i64().map(nexusvl_core::util::when).unwrap_or_else(|| tr!("never"))));
    if let Some(r) = v["lastResult"].as_str() {
        println!("{}", tr!("Result: {result}", result = r));
    }
    if let Some(js) = v["jsRuntime"].as_object() {
        println!("{}", tr!("JS runtime: {kind} {path} ({source})", kind = js["kind"].as_str().unwrap_or(""), path = js["path"].as_str().unwrap_or(""), source = js["source"].as_str().unwrap_or("")));
    } else {
        println!("{}", tr!("JS runtime: not found (YouTube may not work)"));
    }
    Ok(OK)
}

async fn run(args: &[String]) -> Result<i32> {
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "mcp" => {
            let p = paths()?;
            p.ensure()?;
 // : MCP settings.json, 
            let data = p.data.clone();
            let backend: Arc<dyn Backend> = if has(args, "--local") {
                Arc::new(Local(local_core(p).await?))
            } else if let Some(c) = Client::connect(&p.control()).await.filter(|_| has(args, "--remote")) {
                Arc::new(Remote(c, p))
            } else {
                Arc::new(Auto { paths: p, local: Default::default() })
            };
            nexusvl_core::mcp::serve_stdio(backend, Some(data)).await?;
            Ok(OK)
        }
 // Windows nexusvl.exe , chrome-extension://< id>/( native_host::Install::wrapper)
        "native-host" => {
            nexusvl_core::native_host::run(paths()?, sidecar_dir()).await?;
            Ok(OK)
        }
        origin if nexusvl_core::native_host::is_browser_origin(origin) => {
            nexusvl_core::native_host::run(paths()?, sidecar_dir()).await?;
            Ok(OK)
        }
        "install-native-host" => {
            let o = nexusvl_core::native_host::Install {
                ext_id: arg_val(args, "--extension-id"),
                // The command line registers manually: write every browser, so browsers installed later work right away
                all: true,
                ..nexusvl_core::native_host::Install::new(std::env::current_exe()?, paths()?.data)
            };
            for f in nexusvl_core::native_host::install(&o)? {
                println!("{}", tr!("Wrote {path}", path = f.display()));
            }
            Ok(OK)
        }
        "probe" => probe(args).await,
        "download" => download(args).await,
        "update" => update(args).await,
        "engine" => engine(args).await,
        "query" => {
            let b = Auto { paths: paths()?, local: Default::default() };
            let r = b.call(nexusvl_core::agent::CLI_CLIENT.into(), "library_query".into(), json!({"q": args.get(1), "limit": 50})).await?;
            for it in r["items"].as_array().cloned().unwrap_or_default() {
                // The source is the name stored in the library (“Local”, a site name), translated when displayed
                let src = nexusvl_core::i18n::dynamic(it["source"].as_str().unwrap_or(""));
                println!("{:>5}  {:<6} {:<10} {}", it["asset_id"], it["type"].as_str().unwrap_or(""), src, it["title"].as_str().unwrap_or(""));
            }
            eprintln!("{}", tr!("{n} items", n = r["count"]));
            Ok(OK)
        }
        "status" => {
            let p = paths()?;
            let app = Client::connect(&p.control()).await.is_some();
            println!("{}", tr!("Desktop app: {state}", state = if app { tr!("running§desktop state in CLI status") } else { tr!("not running§desktop state in CLI status") }));
            println!("{}", tr!("Data folder: {path}", path = p.data.display()));
            let (s, tb, _) = local_tools(&p);
            println!("{}", tr!("AI assistant access: {mcp}  Advanced mode: {adv}  Auto-update download engine: {auto}", mcp = on_off(s.mcp_on), adv = on_off(s.adv), auto = on_off(s.auto_update)));
            for (n, v) in tb.versions().await {
                println!("{n:<8} {}", v.unwrap_or_else(|| tr!("not found§tool not installed, in CLI status")));
            }
            println!("{}", tr!("yt-dlp source: {source}", source = tb.ytdlp_source()));
            match tb.js_runtime() {
                Some(js) => println!("{}", tr!("JS runtime: {kind} {path} ({source})", kind = js.kind, path = js.path.display(), source = js.source)),
                None => println!("{}", tr!("JS runtime: not found (YouTube may not work)")),
            }
            let px = nexusvl_core::net::status(&s);
            let direct = tr!("direct§no proxy in use, in CLI status");
            let via = px["https"].as_str().or(px["http"].as_str()).unwrap_or(&direct);
            println!("{}", tr!("Proxy: {via} ({mode})", via = via, mode = px["mode"].as_str().unwrap_or("")));
            Ok(OK)
        }
        "help" | "--help" | "-h" => {
            println!("{}", tr!("NexusVL {version}\n\n  nexusvl mcp --stdio\n  nexusvl native-host\n  nexusvl install-native-host [--extension-id ID]\n  nexusvl probe <url> [--json]\n  nexusvl download <url> [--audio] [--format F] [--resolution 1080p] [--preset name] [--out dir] [--items 1,3|all] [--json]\n  nexusvl download <url> --record-live [--max-minutes N] [--json]   Record a live stream: stops and saves after N minutes. Without --max-minutes, Ctrl-C stops and saves, a second Ctrl-C quits right away\n  nexusvl download <url> --sample <MB> [--json]\n  nexusvl update [--force] [--json]\n  nexusvl engine [--health] [--json]\n  nexusvl query [keywords]\n  nexusvl status\n\nExit codes: 0 success, 1 failed, 2 wrong usage, 3 choose items (playlist, multi-video post)", version = env!("CARGO_PKG_VERSION")));
            Ok(OK)
        }
        other => Err(usage(tr!("Unknown command “{cmd}”. Run nexusvl help to see how to use it", cmd = other))),
    }
}

/// `download --record-live` , Ctrl-C : ""(, ), 
/// download ,. Core , 
struct Saver {
    paths: Paths,
 /// Core( Auto )
    local: Arc<tokio::sync::OnceCell<Core>>,
 /// : Ctrl-C 
    before: Vec<u64>,
 /// (, url ): 
    url: String,
}

static SAVER: std::sync::OnceLock<Saver> = std::sync::OnceLock::new();
/// Ctrl-C (" Ctrl-C ")
static CTRL_C_SAVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Saver {
 /// , true; (), , false()
    async fn save(&self) -> bool {
        let any = self.stop_recording().await;
        if any {
            CTRL_C_SAVED.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        any
    }

 /// Ctrl-C : , ()
    fn leftovers(&self) -> Vec<PathBuf> {
        let Some(core) = self.local.get() else { return vec![] };
        core.jobs().into_iter().filter(|j| j.state != nexusvl_core::model::JobState::Done).filter_map(|j| j.rec.and_then(|r| r.raw)).filter(|p| p.exists()).collect()
    }

 /// : , 7 , NexusVL (recordings.rs). 
 /// yt-dlp , ; aria2 , , 
    fn left_behind(&self, left: &[PathBuf]) {
        use nexusvl_core::recordings::{remember, swept, KEEP};
        remember(&self.paths, left);
        for p in left {
            if swept(&self.paths, p) {
 // KEEP (7 ), 
                eprintln!("\n{}", tr!("Exited before the recording was processed. The raw data is in {path} and will be deleted automatically after {n} days (move it somewhere else to keep it)", path = p.display(), n = KEEP.as_secs() / 86_400));
            } else {
 // aria2 ( aria2c )
                let _ = std::fs::remove_file(format!("{}.aria2", p.display()));
                eprintln!("\n{}", tr!("Exited before the recording was processed. What was recorded is in {path} (it hasn't been processed, so some players can't seek in it. Delete it if you don't need it)", path = p.display()));
            }
        }
    }

    async fn stop_recording(&self) -> bool {
        use nexusvl_core::model::JobAction;
        if let Some(core) = self.local.get() {
            let ids: Vec<u64> = core.jobs().into_iter().filter(|j| j.recording()).map(|j| j.id).collect();
            return ids.into_iter().fold(false, |any, id| core.act(id, JobAction::Stop).is_ok() || any);
        }
        let Some(c) = Client::connect(&self.paths.control()).await else { return false };
        let Ok(all) = c.jobs().await else { return false };
        let mine = all.as_array().into_iter().flatten().filter(|j| {
            let id = j["id"].as_u64().unwrap_or(0);
 // : (). " AI ()", 
            let from_cli = j["url"].as_str() == Some(self.url.as_str())
 || j["log"][0][1].as_str().is_some_and(|l| l.starts_with(&format!(" AI ({})", nexusvl_core::agent::CLI_CLIENT)));
            let r = &j["rec"];
            let recording = j["state"] == "run" && j["phase"] == "dl" && r.is_object() && r["until"].is_null() && r["stopping"].as_bool() != Some(true);
            !self.before.contains(&id) && from_cli && recording
        });
        let mut any = false;
        for j in mine {
            if let Some(id) = j["id"].as_u64() {
                any |= c.job_action(id, JobAction::Stop).await.is_ok();
            }
        }
        any
    }
}

/// SIGTERM / SIGINT / SIGHUP ( Ctrl-C, `kill`, ): yt-dlp, ffmpeg, aria2c
///. future , ( FIXES 15 ). 
/// : `download --record-live` , Ctrl-C ""(`Saver`), ; SIGTERM, SIGHUP. 
/// , , 7 (`Saver::left_behind`)
#[cfg(unix)]
fn on_signals() {
    use tokio::signal::unix::{signal, SignalKind};
    for (kind, code) in [(SignalKind::terminate(), 143), (SignalKind::interrupt(), 130), (SignalKind::hangup(), 129)] {
        if let Ok(mut s) = signal(kind) {
            let ctrl_c = code == 130;
            tokio::spawn(async move {
                let mut saving = false;
                while s.recv().await.is_some() {
                    on_stop(ctrl_c, &mut saving, code).await;
                }
            });
        }
    }
}

/// Windows: Ctrl-C unix SIGINT (, ); Ctrl-Break, , 
/// , SIGTERM. 5 , (Job),. 
/// (CREATE_NO_WINDOW), Ctrl-C, 
#[cfg(windows)]
fn on_signals() {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
    if let Ok(mut s) = ctrl_c() {
        tokio::spawn(async move {
            let mut saving = false;
            while s.recv().await.is_some() {
                on_stop(true, &mut saving, 130).await;
            }
        });
    }
    macro_rules! quit_on {
        ($make:expr, $code:expr) => {
            if let Ok(mut s) = $make {
                tokio::spawn(async move {
                    let mut saving = false;
                    while s.recv().await.is_some() {
                        on_stop(false, &mut saving, $code).await;
                    }
                });
            }
        };
    }
    quit_on!(ctrl_break(), 131);
    quit_on!(ctrl_close(), 129);
    quit_on!(ctrl_logoff(), 143);
    quit_on!(ctrl_shutdown(), 143);
}

#[cfg(not(any(unix, windows)))]
fn on_signals() {}

///. `ctrl_c`: Ctrl-C(, , ); 
async fn on_stop(ctrl_c: bool, saving: &mut bool, code: i32) {
    if ctrl_c && !*saving {
        if let Some(sv) = SAVER.get() {
            if sv.save().await {
                *saving = true;
                eprintln!("\n{}", tr!("Saving what was recorded. Press Ctrl-C again to quit right away"));
                return;
            }
        }
    }
 // , ( Ctrl-C, kill, ): , , 
    let left = SAVER.get().map(Saver::leftovers).unwrap_or_default();
    nexusvl_core::tools::kill_all();
    if let Some(sv) = SAVER.get() {
        sv.left_behind(&left);
    }
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
 // Windows "": `nexusvl __ctrl-c <pid>` Ctrl-C ( tools::interrupt). 
 // Ctrl-C : 
    if args.first().map(String::as_str) == Some(nexusvl_core::tools::CTRL_C_ARG) {
        let ok = args.get(1).and_then(|p| p.parse().ok()).is_some_and(nexusvl_core::tools::send_ctrl_c);
        std::process::exit(if ok { 0 } else { 1 });
    }
 // MCP native-host stdout , stderr
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_env_filter(tracing_subscriber::EnvFilter::from_env("CAPTAE_LOG")).init();
    on_signals();
    // Interface language: from Settings (empty = follow the system); hints, errors and help all use it; follows the system when the data directory can't be read
    nexusvl_core::i18n::apply(&paths().map(|p| nexusvl_core::Settings::load(&p.settings()).language).unwrap_or_default());
    let code = match run(&args).await {
        Ok(c) => c,
        Err(e) if e.downcast_ref::<Usage>().is_some() => {
            eprintln!("{e}");
            USAGE
        }
        Err(e) => {
            eprintln!("{e:#}");
            FAILED
        }
    };
 // MCP , run , : 
 // process::exit future, yt-dlp, ffmpeg, aria2c 
    nexusvl_core::tools::kill_all();
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}
