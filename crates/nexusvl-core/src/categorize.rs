//! Library AI categorization: the user's own model (llm.rs, BYOK) sorts items into a few categories by content and gives each item two or three tags.
//!
//! Flow (research and experiments are in the maintainer's local work/library-categories/RESEARCH.md):
//! 1. First organize (`propose`, a background task): for items whose title and description don't show what they are, look at the cover and write one sentence describing it (stored as asset_cache's ai_caption, also added to full-text search) →
//!    ask the model for 4 to 8 categories (low thinking on) → file item by batch (thinking off). The result is kept in memory so the user can review, rename, merge or delete it in the app.
//! 2. Only when the user confirms (`apply`) is it written to the library: create categories, place items, add AI tags. The same request asked twice gives different categories, so the set of categories must be fixed after the user confirms it.
//! 3. Items downloaded later (`on_added`) are placed into the fixed categories; converted and trimmed results follow their original item. “File the uncategorized items” (`file_items`) likewise only ever places into existing categories.
//! 4. Items the user filed by hand (category_by = user) are never touched by the AI, and are passed into the prompt as examples; categories the user created, or that hold the user's own items, are kept when reorganizing.
//!
//! Only the title, description, source, uploader, duration, the user's tags and the AI's cover description are sent to the model; when the content isn't clear the cover is attached (can be turned off in Settings),
//! and for items with subtitles the first 300 characters are attached (the pre-organize summary shows the counts, `Estimate`). File paths (which contain the user name) and cookies are never sent.

use crate::library::{Asset, Category, Pick};
use crate::llm::{self, Chat, Llm, Part, Usage};
use crate::queue::Core;
use crate::tasks::Reporter;
use crate::tr;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// How many items per filing batch: 45 at a time was fine in experiments; with 40 per batch fewer retries happen when something goes wrong
const ASSIGN_BATCH: usize = 40;
/// How many covers per batch
const CAPTION_BATCH: usize = 6;
/// How many items the model sees at most when proposing categories
const SAMPLE: usize = 400;
/// Anything below this confidence goes to uncategorized (in experiments the model gave 0.3 to items it couldn't judge)
const MIN_CONF: f64 = 0.35;
/// How many items automatic categorization catches up with at most in one go (fills in the ones missed last time on startup)
const SWEEP_MAX: usize = 200;

#[derive(Default)]
pub struct State {
    /// Result that has been worked out and is waiting for the user's confirmation
    pending: Mutex<Option<Pending>>,
    /// Automatic categorization runs one at a time instead of firing a pile of requests at once
    auto: tokio::sync::Mutex<()>,
}

struct Pending {
    proposal: Proposal,
    /// Asset id → (category key, None if unfiled; AI tags)
    assign: HashMap<i64, (Option<String>, Vec<String>)>,
}

/// One category in a proposal
#[derive(Debug, Clone, Serialize)]
pub struct PCat {
    pub key: String,
    pub name: String,
    pub desc: String,
    /// How many items will go into it
    pub count: u64,
    /// A few covers (so the app can show roughly what this category is)
    pub samples: Vec<Sample>,
    /// The existing category (when reorganizing)
    pub id: Option<i64>,
    /// Created by the user, or holds items the user placed by hand: this organize run leaves it alone
    pub fixed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub id: i64,
    pub title: String,
    pub thumb: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Proposal {
    pub categories: Vec<PCat>,
    /// How many items this run looked at
    pub total: u64,
    /// Of those, how many ended up unfiled and will stay uncategorized
    pub none: u64,
    pub usage: Usage,
}

/// A change the user makes to a category before confirming
#[derive(Debug, Clone, Deserialize)]
pub struct Edit {
    pub key: String,
    pub name: Option<String>,
    pub desc: Option<String>,
    /// Merge into another category (by key)
    pub into: Option<String>,
    /// Drop this category, moving its items back to uncategorized
    #[serde(default)]
    pub drop: bool,
}

/// Shown to the user before organizing starts: how much will be sent, and where
#[derive(Debug, Clone, Serialize)]
pub struct Estimate {
    #[serde(rename = "hasModel")]
    pub has_model: bool,
    pub host: String,
    pub model: String,
    /// yes / no / empty (unknown)
    pub vision: String,
    /// Items to organize
    pub items: u64,
    /// Of those, how many will have their cover attached
    pub covers: u64,
    /// Of those, how many will have the start of their subtitles attached (unclear content with subtitles, see `speech_of`)
    pub speech: u64,
    /// Rough token count (input plus output)
    pub tokens: u64,
    /// How many categories already exist (if any, this is a “reorganize”)
    pub existing: u64,
    /// Items the user filed by hand (untouched by this run)
    #[serde(rename = "userFiled")]
    pub user_filed: u64,
}

/// Title and description don't show what it is: the description is very short, or the title is just the page name (“Home / X”, “Flo (@flohoeller) / X”)
pub fn thin(a: &Asset) -> bool {
    let t = a.title.trim();
    a.desc.trim().chars().count() < 40 || t.ends_with("/ X") || t.ends_with("/X")
}

fn want_covers(s: &crate::Settings) -> bool {
    s.ai_send_covers && s.llm_vision != "no"
}

/// One item as sent to the model: only the fields categorization needs, empty ones are left out
fn brief(a: &Asset, caption: Option<&str>, speech: &str) -> Value {
    let mut v = json!({"id": a.id, "type": a.kind, "title": a.title});
    let o = v.as_object_mut().unwrap();
    let mut put = |k: &str, x: Value| {
        o.insert(k.into(), x);
    };
    if !a.src.is_empty() {
        put("site", json!(a.src));
    }
    if !a.uploader.is_empty() {
        put("uploader", json!(a.uploader));
    }
    let page = if a.page.is_empty() { &a.url } else { &a.page };
    if !page.is_empty() {
        put("page", json!(page.chars().take(120).collect::<String>()));
    }
    if let Some(d) = a.duration.filter(|d| *d > 0.0) {
        put("minutes", json!((d / 6.0).round() / 10.0));
    }
    let desc: String = a.desc.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(400).collect();
    if !desc.is_empty() {
        put("desc", json!(desc));
    }
    let user_tags: Vec<&String> = a.tags.iter().filter(|t| !a.ai_tags.contains(t)).collect();
    if !user_tags.is_empty() {
        put("tags", json!(user_tags));
    }
    if let Some(c) = caption.filter(|c| !c.is_empty()) {
        put("cover", json!(c));
    }
    if !speech.is_empty() {
        put("speech", json!(speech));
    }
    v
}

/// The start of the subtitle text: audio and video whose description doesn't show what they are rely on it
fn speech_of(core: &Core, a: &Asset) -> String {
    if !a.has_transcript || !thin(a) {
        return String::new();
    }
    core.lib.transcript(a.id).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

fn caption_of(core: &Core, id: i64) -> Option<String> {
    core.lib.cache_get(id, "ai_caption").ok().flatten().map(|(v, _)| v)
}

fn lang() -> &'static str {
    llm::lang_name(crate::i18n::current())
}

fn need_model(core: &Core) -> Result<Llm> {
    Llm::from_settings(&core.settings()).ok_or_else(|| anyhow!("NO_MODEL: {}", tr!("No AI model set up yet. Add the address and model name in Settings › AI model")))
}

/* ---------------- Cover captions ---------------- */

/// Items whose content isn't clear, that have a cover and haven't been looked at yet: look at the cover in batches and write one sentence. Remember when the model can't see images (llm_vision = no) and skip covers for the rest of this run
async fn captions(core: &Core, llm: &Llm, items: &[Asset], usage: &mut Usage, mut on: impl FnMut(usize, usize)) -> Result<()> {
    if !want_covers(&core.settings()) {
        return Ok(());
    }
    let todo: Vec<&Asset> = items.iter().filter(|a| thin(a) && a.thumb.as_ref().is_some_and(|t| t.exists()) && caption_of(core, a.id).is_none()).collect();
    let system = format!(
        "You describe covers of items in a person's media library. For each item you get its metadata and its cover image (a video frame, album art or the image itself). \
Write one short sentence in {} saying what the item is about: the subject, what is shown, and any visible text that tells the topic. Don't guess beyond what you can see and read. \
Reply with JSON only: {{\"items\":[{{\"id\":0,\"caption\":\"\"}}]}}",
        lang()
    );
    let http = core.http();
    let mut done = 0;
    for chunk in todo.chunks(CAPTION_BATCH) {
        on(done, todo.len());
        let mut parts = vec![Part::Text("Items follow. Each item's JSON is followed by its cover image.".into())];
        for a in chunk {
            parts.push(Part::Text(brief(a, None, "").to_string()));
            parts.push(Part::Image(a.thumb.clone().unwrap()));
        }
        let r = llm::chat_json(&http, llm, &Chat::new(system.clone(), parts).json()).await;
        let (v, u) = match r {
            Ok(x) => x,
            // 400: most likely this model doesn't accept images. Remember it and only send text from now on
            Err(e) if e.downcast_ref::<llm::HttpError>().is_some_and(|h| h.status == 400) => {
                tracing::info!("The model doesn't accept images, sending text only this time: {e}");
                let _ = core.patch_settings(&json!({"llmVision": "no"}));
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        usage.add(&u);
        let ids: HashSet<i64> = chunk.iter().map(|a| a.id).collect();
        for it in v["items"].as_array().into_iter().flatten() {
            let (Some(id), Some(c)) = (it["id"].as_i64(), it["caption"].as_str()) else { continue };
            let c: String = c.trim().chars().take(200).collect();
            if ids.contains(&id) && !c.is_empty() {
                core.lib.cache_set_indexed(id, "ai_caption", &c)?;
            }
        }
        done += chunk.len();
    }
    on(done, todo.len());
    Ok(())
}

/* ---------------- Proposing categories ---------------- */

/// What the model sees when proposing categories: the newest 250 items, plus an even sample of older ones
fn sample(items: &[Asset]) -> Vec<&Asset> {
    if items.len() <= SAMPLE {
        return items.iter().collect();
    }
    let head = 250;
    let rest = &items[head..];
    let step = rest.len() as f64 / (SAMPLE - head) as f64;
    let mut v: Vec<&Asset> = items[..head].iter().collect();
    v.extend((0..SAMPLE - head).map(|i| &rest[((i as f64 * step) as usize).min(rest.len() - 1)]));
    v
}

/// Which existing categories this run leaves alone: the ones the user created, or that hold items the user placed by hand
fn fixed_ids(core: &Core, cats: &[Category]) -> HashSet<i64> {
    let held: HashSet<i64> = core.lib.user_filed().unwrap_or_default().into_iter().filter_map(|(_, c)| c).collect();
    cats.iter().filter(|c| c.by == "user" || held.contains(&c.id)).map(|c| c.id).collect()
}

/// How many categories to propose: follows the item count, averaging seven or eight items per category. 45 items gives at most 6 categories, 60+ gives at most 8, a tiny library 2 to 3.
/// (Measured with a real model: at 45 items it was asked for “4 to 8 categories”, produced 8, and a few held only two or three items)
fn category_range(n: usize) -> (usize, usize) {
    let hi = (n / 7).clamp(3, 8);
    (hi.min(4).min(if n < 14 { 2 } else { 3 }), hi)
}

async fn taxonomy(core: &Core, llm: &Llm, items: &[Asset], cats: &[Category], fixed: &HashSet<i64>, usage: &mut Usage) -> Result<Vec<PCat>> {
    let (lo, hi) = category_range(items.len());
    let mut system = format!(
        "You organize a person's media library: videos, audio and images they downloaded from websites.\n\
Design a small set of categories ({lo} to {hi} in total) that this person would use like folders to browse the library.\n\
Rules:\n\
- Prefer fewer, broader categories. Each category should hold several items; don't make a category for just one or two items.\n\
- Categories describe what the content is (topic, genre or purpose). Don't make categories by website, file type or language: the app already filters by those.\n\
- Name each category in {lang}, short (at most 6 characters, or 3 words in languages that need more). Give each a one-sentence description in {lang}.\n\
- Avoid a catch-all category such as \"Other\": items that fit nowhere can stay uncategorized.\n\
- New categories get the keys n1, n2, n3 and so on.\n",
        lang = lang(),
        lo = lo,
        hi = hi
    );
    if !cats.is_empty() {
        system.push_str("The person already has these categories:\n");
        for c in cats {
            let how = if fixed.contains(&c.id) { "fixed: keep it exactly as it is" } else { "replaceable: keep it (same key, you may improve the name or description) or drop it" };
            system.push_str(&format!("- key e{}: {} ({}) [{how}]\n", c.id, c.name, c.desc));
        }
    }
    system.push_str("Reply with JSON only: {\"categories\":[{\"key\":\"\",\"name\":\"\",\"desc\":\"\"}]}");
    let lines: String = sample(items).iter().map(|a| brief(a, caption_of(core, a.id).as_deref(), &speech_of(core, a)).to_string() + "\n").collect();
    let (v, u) = llm::chat_json(&core.http(), llm, &Chat::new(system, vec![Part::Text(lines)]).json().think(true)).await?;
    usage.add(&u);
    // The reply's JSON has no categories array (answering something else): treat it as a failure. Otherwise a reorganize would keep only the fixed categories added back below, and confirming would delete everything the AI built before
    if !v["categories"].is_array() {
        bail!(tr!("The AI model's reply wasn't in the expected format"));
    }
    let mut out: Vec<PCat> = vec![];
    let mut names = HashSet::new();
    // The prompt asks for at most hi categories; if the model gives more, keep only the first hi (fixed categories don't count, they're all added back below)
    let mut fresh = 0;
    for c in v["categories"].as_array().into_iter().flatten() {
        let key = c["key"].as_str().unwrap_or("").trim().to_string();
        let name: String = c["name"].as_str().unwrap_or("").trim().chars().take(24).collect();
        if key.is_empty() || name.is_empty() || !names.insert(name.to_lowercase()) || out.iter().any(|x| x.key == key) {
            continue;
        }
        let id = key.strip_prefix('e').and_then(|n| n.parse::<i64>().ok()).filter(|id| cats.iter().any(|c| c.id == *id));
        let is_fixed = id.is_some_and(|i| fixed.contains(&i));
        if !is_fixed {
            if fresh >= hi {
                continue;
            }
            fresh += 1;
        }
        // Fixed categories stay exactly as they were (a rename by the model doesn't count)
        let (name, desc) = match id.and_then(|id| cats.iter().find(|c| c.id == id && fixed.contains(&c.id))) {
            Some(c) => (c.name.clone(), c.desc.clone()),
            None => (name, c["desc"].as_str().unwrap_or("").trim().chars().take(120).collect()),
        };
        out.push(PCat { key, name, desc, count: 0, samples: vec![], id, fixed: is_fixed });
    }
    // Add back fixed categories the model left out
    for c in cats.iter().filter(|c| fixed.contains(&c.id)) {
        if !out.iter().any(|x| x.id == Some(c.id)) {
            out.push(PCat { key: format!("e{}", c.id), name: c.name.clone(), desc: c.desc.clone(), count: 0, samples: vec![], id: Some(c.id), fixed: true });
        }
    }
    if out.is_empty() {
        bail!(tr!("The AI model didn't suggest any categories. Try again"));
    }
    Ok(out)
}

/* ---------------- Filing ---------------- */

type Assigned = HashMap<i64, (Option<String>, Vec<String>)>;

/// Place items into the given categories batch by batch. Returns asset id → (key or None, tags).
/// Only what the model answered: answering “none of them fit” (empty key, low confidence) is None; items the model left out are absent, so the caller must not touch them (their existing category and tags stay)
async fn assign(core: &Core, llm: &Llm, items: &[Asset], cats: &[(String, String, String)], usage: &mut Usage, mut on: impl FnMut(usize, usize)) -> Result<Assigned> {
    let mut system = String::from("You file items of a person's media library into categories.\nCategories:\n");
    for (k, n, d) in cats {
        system.push_str(&format!("- {k}: {n}{}\n", if d.is_empty() { String::new() } else { format!(" ({d})") }));
    }
    system.push_str(&format!(
        "Put each item into exactly one category by its key. If none fits at all, use \"\" as the key.\n\
Also give up to 3 short tags in {} that help find the item later: specific names of brands, people, products, places or events. Don't repeat the category name.\n\
And a confidence from 0 to 1.\n",
        lang()
    ));
    let examples = core.lib.user_examples(12).unwrap_or_default();
    if !examples.is_empty() {
        system.push_str("How the person filed some items themselves (follow their way of sorting):\n");
        for (a, cat) in &examples {
            system.push_str(&format!("- \"{}\" → {cat}\n", a.title.chars().take(80).collect::<String>()));
        }
    }
    system.push_str("Reply with JSON only: {\"items\":[{\"id\":0,\"cat\":\"\",\"tags\":[],\"conf\":0.0}]}");
    let keys: HashMap<&str, &str> = cats.iter().map(|(k, n, _)| (k.as_str(), n.as_str())).collect();
    let http = core.http();
    let mut out = HashMap::new();
    let mut done = 0;
    for chunk in items.chunks(ASSIGN_BATCH) {
        on(done, items.len());
        let lines: String = chunk.iter().map(|a| brief(a, caption_of(core, a.id).as_deref(), &speech_of(core, a)).to_string() + "\n").collect();
        let chat = Chat::new(system.clone(), vec![Part::Text(lines)]).json();
        // Reply isn't JSON, or has no items array in it (answered something else, said “can't split”): ask once more, and if it's still wrong treat this run as failed and write nothing.
        // It can't be treated as “nothing in this batch was filed”: confirming would wipe their existing category and AI tags
        let mut reply = None;
        for _ in 0..2 {
            let r = llm::chat(&http, llm, &chat).await?;
            usage.add(&r.usage);
            match llm::parse_json(&r.text) {
                Ok(v) if v["items"].is_array() => {
                    reply = Some(v);
                    break;
                }
                _ => tracing::info!("The filing reply wasn't in the expected format, asking once more"),
            }
        }
        let Some(v) = reply else { bail!(tr!("The AI model's reply wasn't in the expected format")) };
        let ids: HashSet<i64> = chunk.iter().map(|a| a.id).collect();
        for it in v["items"].as_array().into_iter().flatten() {
            let Some(id) = it["id"].as_i64().filter(|id| ids.contains(id)) else { continue };
            let key = it["cat"].as_str().unwrap_or("").trim();
            let conf = it["conf"].as_f64().unwrap_or(1.0);
            let cat_name = keys.get(key).copied();
            let key = cat_name.filter(|_| conf >= MIN_CONF).map(|_| key.to_string());
            let mut tags: Vec<String> = vec![];
            for t in it["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str()) {
                let t = t.trim().trim_start_matches('#').to_string();
                let same_as_cat = cat_name.is_some_and(|n| n.eq_ignore_ascii_case(&t));
                if !t.is_empty() && t.chars().count() <= 24 && !same_as_cat && !tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                    tags.push(t);
                }
            }
            tags.truncate(3);
            out.insert(id, (key, tags));
        }
        done += chunk.len();
    }
    on(done, items.len());
    Ok(out)
}

/* ---------------- First organize / reorganize ---------------- */

pub fn estimate(core: &Core) -> Result<Estimate> {
    let s = core.settings();
    let llm = Llm::from_settings(&s);
    let items = core.lib.pick(&Pick::NotByUser)?;
    let covers = if want_covers(&s) { items.iter().filter(|a| thin(a) && a.thumb.as_ref().is_some_and(|t| t.exists()) && caption_of(core, a.id).is_none()).count() } else { 0 };
    let speech = items.iter().filter(|a| a.has_transcript && thin(a)).count() as u64;
    let (cats, _) = core.lib.categories()?;
    let n = items.len() as u64;
    // Experiment: each item is about 150 input tokens and 46 output; the sample is sent again when proposing categories; a cover is about 290 tokens;
    // the first 300 characters of subtitles (about 300 tokens in Chinese, far fewer in English) are sent once when proposing and once when filing
    let tokens = n * 200 + (n.min(SAMPLE as u64)) * 150 + covers as u64 * 350 + speech * 400 + 2000;
    let user_filed = core.lib.user_filed()?.len() as u64;
    Ok(Estimate {
        has_model: llm.is_some(),
        host: llm.as_ref().map(|l| l.host()).unwrap_or_default(),
        model: llm.as_ref().map(|l| l.model.clone()).unwrap_or_default(),
        vision: s.llm_vision.clone(),
        items: n,
        covers: covers as u64,
        speech,
        tokens,
        existing: cats.len() as u64,
        user_filed,
    })
}

/// Organize: look at covers → propose categories → file items. The result waits for the user to confirm (`apply`); this step doesn't change the library (except cover captions, which are a cache anyway)
pub async fn propose(core: &Core, rep: &Reporter) -> Result<Proposal> {
    let llm = need_model(core)?;
    let items = core.lib.pick(&Pick::NotByUser)?;
    if items.is_empty() {
        bail!(tr!("There's nothing to organize"));
    }
    let (cats, _) = core.lib.categories()?;
    let fixed = fixed_ids(core, &cats);
    let mut usage = Usage::default();

    // Cover captions: take up the first 30% of the progress
    captions(core, &llm, &items, &mut usage, |d, n| {
        if n > 0 {
            rep.progress(0.3 * d as f64 / n as f64, tr!("Looking at thumbnails {done} / {total}", done = d, total = n), None);
        }
    })
    .await?;
    // Re-read after looking at covers (full-text search and descriptions have been updated)
    let items = core.lib.pick(&Pick::NotByUser)?;

    rep.progress(0.3, tr!("Working out categories"), None);
    let pcats = taxonomy(core, &llm, &items, &cats, &fixed, &mut usage).await?;

    let list: Vec<(String, String, String)> = pcats.iter().map(|c| (c.key.clone(), c.name.clone(), c.desc.clone())).collect();
    let assigned = assign(core, &llm, &items, &list, &mut usage, |d, n| {
        rep.progress(0.4 + 0.6 * d as f64 / n.max(1) as f64, tr!("Filing {done} / {total}", done = d, total = n), None);
    })
    .await?;

    let mut pcats = pcats;
    for c in &mut pcats {
        let mine: Vec<&Asset> = items.iter().filter(|a| assigned.get(&a.id).and_then(|x| x.0.as_deref()) == Some(c.key.as_str())).collect();
        c.count = mine.len() as u64;
        // Pick covers that have an image
        let mut with_thumb: Vec<&&Asset> = mine.iter().filter(|a| a.thumb.as_ref().is_some_and(|t| t.exists())).collect();
        with_thumb.truncate(4);
        c.samples = with_thumb.into_iter().map(|a| Sample { id: a.id, title: a.title.clone(), thumb: a.thumb.clone() }).collect();
        // Count the ones already in a fixed category (placed by the user) too
        if let Some(id) = c.id {
            c.count += core.lib.user_filed()?.into_iter().filter(|(_, cat)| *cat == Some(id)).count() as u64;
        }
    }
    let none = items.iter().filter(|a| assigned.get(&a.id).and_then(|x| x.0.as_ref()).is_none()).count() as u64;
    let proposal = Proposal { categories: pcats, total: items.len() as u64, none, usage };
    // Items the model answered “none of them fit” for are recorded too (confirming puts them back to uncategorized and marks them AI-sorted); items the model left out are not, so confirming leaves them alone
    *core.categorize.pending.lock().unwrap() = Some(Pending { proposal: proposal.clone(), assign: assigned });
    Ok(proposal)
}

#[derive(Debug, Clone, Serialize)]
pub struct Applied {
    pub categories: u64,
    pub filed: u64,
    pub none: u64,
}

/// One category kept at confirmation time: what it's finally called
struct Keep<'a> {
    key: &'a str,
    c: &'a PCat,
    name: String,
    desc: String,
    /// Renamed by the user counts as the user's (kept on future reorganizes too)
    renamed: bool,
}

/// The user confirmed (possibly after renaming, merging, dropping a few): write to the library.
/// First work out each kept category's final name and check for duplicates, then write in one transaction (create categories, delete categories, place items, add tags); anything failing rolls everything back.
/// The organizing result is taken only after the write succeeds: on a duplicate name or a write error the user can adjust and click again without paying to organize all over
pub fn apply(core: &Core, edits: &[Edit]) -> Result<Applied> {
    let mut pending = core.categorize.pending.lock().unwrap();
    let Some(p) = pending.as_ref() else {
        bail!(tr!("The organizing result is no longer available. Organize again"));
    };
    let cats = &p.proposal.categories;
    // Fixed categories (user-created, or holding items the user placed) don't take renames, merges or drops: the app doesn't offer those either
    let edit = |k: &str| edits.iter().find(|e| e.key == k).filter(|_| !cats.iter().any(|c| c.key == k && c.fixed));
    // Where to merge: follow into to the last surviving category (guarding against cycles)
    let resolve = |k: &str| -> Option<String> {
        let mut cur = k.to_string();
        for _ in 0..16 {
            match edit(&cur) {
                Some(e) if e.drop => return None,
                Some(Edit { into: Some(t), .. }) if t != &cur => cur = t.clone(),
                _ => return cats.iter().any(|c| c.key == cur).then_some(cur),
            }
        }
        None
    };
    // In the order the user arranged (the order of edits); anything not in edits follows in the proposal's order
    let mut keys: Vec<&str> = edits.iter().map(|e| e.key.as_str()).filter(|k| cats.iter().any(|c| c.key == *k)).collect();
    for c in cats {
        if !keys.contains(&c.key.as_str()) {
            keys.push(&c.key);
        }
    }
    let mut keep: Vec<Keep> = vec![];
    let mut names: HashMap<String, &str> = HashMap::new();
    for k in keys {
        if resolve(k).as_deref() != Some(k) || keep.iter().any(|x| x.key == k) {
            continue; // dropped or merged away
        }
        let c = cats.iter().find(|c| c.key == k).unwrap();
        let e = edit(k);
        let name = e.and_then(|e| e.name.clone()).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| c.name.clone());
        let desc = e.and_then(|e| e.desc.clone()).unwrap_or_else(|| c.desc.clone());
        // Two categories renamed to the same name: say so, don't quietly merge them (use “merge into another category” to merge).
        // Case is compared the way SQLite's lower() does (ASCII only), same as duplicate checks in add_category and update_category
        if names.insert(name.to_ascii_lowercase(), k).is_some() {
            bail!(tr!("There's already a category called “{name}”", name = name));
        }
        let renamed = name != c.name;
        keep.push(Keep { key: k, c, name, desc, renamed });
    }
    let r = core.lib.write(|t| {
        let (old, _) = t.categories()?;
        // Work from the current library: categories the user (or the AI assistant) placed items into by hand after organizing started aren't deleted either, their items stay in them
        let held = t.user_held()?;
        // Which existing category each kept one maps to (ones deleted in the meantime count as new)
        let cur: Vec<Option<&Category>> = keep.iter().map(|x| x.c.id.and_then(|id| old.iter().find(|o| o.id == id))).collect();
        // A newly proposed category with the same name as one the AI built before: reuse the old one (its id doesn't change, so a sidebar or filter selecting it won't jump; items the model left out stay in it too)
        let new_names: HashSet<String> = keep.iter().zip(&cur).filter(|(_, c)| c.is_none()).map(|(x, _)| x.name.to_ascii_lowercase()).collect();
        // Delete first: ones the AI built before, not kept this time, whose name isn't reused by a new one (their items are re-placed below).
        // Delete before rename: renaming an existing category to the name of an old one being deleted doesn't count as a duplicate
        for o in &old {
            let kept = cur.iter().any(|c| c.is_some_and(|c| c.id == o.id));
            if o.by == "ai" && !kept && !held.contains(&o.id) && !new_names.contains(&o.name.to_ascii_lowercase()) {
                t.delete_category(o.id)?;
            }
        }
        let mut ids: HashMap<&str, i64> = HashMap::new();
        // Update existing categories first, then create new ones: an existing one renamed means a new one can't pick it up by its old name
        for (x, cur) in keep.iter().zip(&cur) {
            if let Some(o) = cur {
                // Fixed categories stay as they are (name and description from the current library, not overwritten with the snapshot from proposal time)
                if !x.c.fixed {
                    t.update_category(o.id, (o.name != x.name).then_some(x.name.as_str()), Some(&x.desc), x.renamed.then_some("user"))?;
                }
                ids.insert(x.key, o.id);
            }
        }
        for (x, cur) in keep.iter().zip(&cur) {
            if cur.is_some() {
                continue;
            }
            // Newly proposed; or it existed before and was deleted in the meantime: create one (or reuse one with the same name, see add_category)
            let id = t.add_category(&x.name, &x.desc, if x.renamed || x.c.fixed { "user" } else { "ai" })?;
            // Reusing one the AI built before: its description becomes this run's. A user-created category with the same name is left as it is
            if old.iter().any(|o| o.id == id && o.by == "ai") {
                t.update_category(id, None, Some(&x.desc), x.renamed.then_some("user"))?;
            }
            ids.insert(x.key, id);
        }
        let mut order: Vec<i64> = keep.iter().map(|x| ids[x.key]).collect();
        let mut filed = 0;
        let mut none = 0;
        for (aid, (key, tags)) in &p.assign {
            let cat = key.as_deref().and_then(resolve).and_then(|k| ids.get(k.as_str()).copied());
            // Ones the user changed or deleted by hand in the meantime are not written (checked in file_ai)
            if !t.file_ai(*aid, cat, tags)? {
                continue;
            }
            if cat.is_some() {
                filed += 1;
            } else {
                none += 1;
            }
        }
        // Ordering: the ones kept this time first, the rest of the old (the user's) after them
        let (now, _) = t.categories()?;
        for c in now {
            if !order.contains(&c.id) {
                order.push(c.id);
            }
        }
        t.reorder_categories(&order)?;
        Ok(Applied { categories: ids.len() as u64, filed, none })
    })?;
    pending.take();
    drop(pending);
    core.emit_library();
    Ok(r)
}

/// Discard this organizing result
pub fn discard(core: &Core) {
    core.categorize.pending.lock().unwrap().take();
}

/* ---------------- Filing into existing categories ---------------- */

/// File into existing categories (“file the uncategorized items”, newly downloaded items, catch-up on startup). Writes straight to the library, marked as placed by the AI. Returns (filed, unfiled)
pub async fn file_items(core: &Core, pick: &Pick, rep: Option<&Reporter>) -> Result<(u64, u64)> {
    let llm = need_model(core)?;
    let (cats, _) = core.lib.categories()?;
    if cats.is_empty() {
        bail!(tr!("There are no categories yet. Organize with AI first"));
    }
    let mut items = core.lib.pick(pick)?;
    items.retain(|a| a.category_by != "user");
    if let Pick::Never = pick {
        items.truncate(SWEEP_MAX);
    }
    if items.is_empty() {
        return Ok((0, 0));
    }
    let mut usage = Usage::default();
    captions(core, &llm, &items, &mut usage, |d, n| {
        if let (Some(r), true) = (rep, n > 0) {
            r.progress(0.3 * d as f64 / n as f64, tr!("Looking at thumbnails {done} / {total}", done = d, total = n), None);
        }
    })
    .await?;
    let ids: Vec<i64> = items.iter().map(|a| a.id).collect();
    let items = core.lib.pick(&Pick::Ids(ids))?;
    let list: Vec<(String, String, String)> = cats.iter().map(|c| (format!("c{}", c.id), c.name.clone(), c.desc.clone())).collect();
    let assigned = assign(core, &llm, &items, &list, &mut usage, |d, n| {
        if let Some(r) = rep {
            r.progress(0.3 + 0.7 * d as f64 / n.max(1) as f64, tr!("Filing {done} / {total}", done = d, total = n), None);
        }
    })
    .await?;
    let (filed, none) = core.lib.write(|t| {
        let (mut filed, mut none) = (0u64, 0u64);
        for a in &items {
            // An item the model left out isn't touched: a newly downloaded one stays “not organized” and is filed on the next startup
            let Some((key, tags)) = assigned.get(&a.id) else {
                none += 1;
                continue;
            };
            let cat = key.as_deref().and_then(|k| k.strip_prefix('c')).and_then(|n| n.parse::<i64>().ok());
            // Items the user changed by hand while waiting for the reply, or whose target category was deleted, are not written (checked in file_ai, in the same transaction as the write)
            if t.file_ai(a.id, cat, tags)? && cat.is_some() {
                filed += 1;
            } else {
                none += 1;
            }
        }
        Ok((filed, none))
    })?;
    tracing::info!("Filed {} items ({} left unfiled), used {} + {} tokens", filed + none, none, usage.prompt, usage.completion);
    Ok((filed, none))
}

/// Automatic categorization is on, and both a model and categories exist
fn auto_ready(core: &Core) -> bool {
    let s = core.settings();
    s.ai_auto_categorize && Llm::from_settings(&s).is_some() && core.lib.categories().map(|(c, _)| !c.is_empty()).unwrap_or(false)
}

/// A newly added item: converted and trimmed results follow their original item; downloaded ones are filed into existing categories in the background (when automatic categorization is on). Failures are kept and retried on the next startup
pub fn on_added(core: &Core, id: i64) {
    let core = core.clone();
    tokio::spawn(async move {
        let Ok(Some(a)) = core.lib.get(id) else { return };
        if let Some(p) = a.parent_id.and_then(|p| core.lib.get(p).ok().flatten()) {
            if !p.category_by.is_empty() && core.lib.set_category(&[id], p.category_id, &p.category_by).is_ok() {
                core.emit_library();
            }
            return;
        }
        if !auto_ready(&core) {
            return;
        }
        let _g = core.categorize.auto.lock().await;
        match file_items(&core, &Pick::Ids(vec![id]), None).await {
            Ok(_) => core.emit_library(),
            Err(e) => tracing::info!("This newly downloaded item wasn't categorized automatically (will retry on the next startup): {e}"),
        }
    });
}

/// After the desktop app starts: catch up on anything not organized yet (missed last time, or added by the command line while NexusVL was closed)
pub async fn sweep(core: &Core) {
    if !auto_ready(core) {
        return;
    }
    let _g = core.categorize.auto.lock().await;
    match file_items(core, &Pick::Never, None).await {
        Ok((f, n)) if f + n > 0 => core.emit_library(),
        Ok(_) => {}
        Err(e) => tracing::info!("The catch-up categorization on startup didn't finish: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::NewAsset;
    use crate::llm::testkit;
    use crate::{Options, Paths};
    use std::sync::Arc;

    async fn core(dir: &std::path::Path) -> Core {
        Core::open(Options { paths: Paths::portable(dir), sidecar_dir: None, restore: false }).await.unwrap()
    }

    fn add(core: &Core, title: &str, desc: &str, thumb: Option<std::path::PathBuf>) -> i64 {
        let path = core.paths.movies.join(format!("{}.mp4", title.replace('/', "_")));
        std::fs::write(&path, b"x").unwrap();
        core.lib.add(&NewAsset { kind: "video".into(), title: title.into(), description: desc.into(), site: "YouTube".into(), path, thumb, ..Default::default() }).unwrap()
    }

    /// Fake model: recognizes which step it is from the system prompt and returns a fixed result
    fn fake_model() -> testkit::Handler {
        Arc::new(|v: &Value| {
            let sys = v["messages"][0]["content"].as_str().unwrap_or("");
            let user: String = match &v["messages"][1]["content"] {
                Value::String(s) => s.clone(),
                Value::Array(a) => a.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            let items: Vec<Value> = user.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|x| x.get("id").is_some()).collect();
            let ids: Vec<i64> = items.iter().filter_map(|x| x["id"].as_i64()).collect();
            if sys.starts_with("You describe covers") {
                let out: Vec<Value> = ids.iter().map(|id| json!({"id": id, "caption": "A person introducing a scheduling app"})).collect();
                return (200, json!({"items": out}).to_string());
            }
            if sys.starts_with("You organize") {
                return (200, json!({"categories": [{"key": "n1", "name": "Tech", "desc": "Software and hardware"}, {"key": "n2", "name": "Music", "desc": "Music videos and performances"}]}).to_string());
            }
            // Filing: titles starting with Music go to Music, the rest to the other category; in each batch the item with the largest id gets a very low confidence.
            // The user renames the non-Music category before this run (Tech → Gadgets), so pick it by "not Music" rather than by its old name.
            let re = regex::Regex::new(r"^- ([a-z]\d+): (.+)$").unwrap();
            let key_of = |word: &str| sys.lines().filter_map(|l| re.captures(l)).find(|c| c[2].contains(word)).map(|c| c[1].to_string()).unwrap_or_default();
            let music = key_of("Music");
            let tech = sys.lines().filter_map(|l| re.captures(l)).map(|c| c[1].to_string()).find(|k| *k != music).unwrap_or_default();
            let (tech, music) = (tech, music);
            let max = ids.iter().copied().max().unwrap_or(0);
            let out: Vec<Value> = items
                .iter()
                .map(|x| {
                    let id = x["id"].as_i64().unwrap();
                    let m = x["title"].as_str().unwrap_or("").starts_with("Music");
                    json!({"id": id, "cat": if m { &music } else { &tech }, "tags": ["Microsoft", "Tech", "Copilot"], "conf": if id == max { 0.2 } else { 0.9 }})
                })
                .collect();
            (200, json!({"items": out}).to_string())
        })
    }

    /// One organize run: proposing doesn't change the library, only confirming writes; a renamed category counts as the user's; uncertain items go to uncategorized; AI tags don't repeat the category name;
    /// items added afterwards are filed into existing categories, converted ones follow their original item
    #[tokio::test]
    async fn propose_apply_and_file_new() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, seen) = testkit::serve(fake_model()).await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake", "llmApiKey": "sk-x", "llmVision": "yes"})).unwrap();
        let thumb = dir.path().join("t.jpg");
        std::fs::write(&thumb, b"\xff\xd8\xff").unwrap();
        let a = add(&core, "Meet Copilot", &"Copilot is your AI companion for work and life. ".repeat(3), None);
        let b = add(&core, "Music video Not The End", &"Official music video by the class of 2025, recorded live. ".repeat(2), None);
        let c = add(&core, "Home / X", "", Some(thumb.clone()));

        let est = estimate(&core).unwrap();
        assert_eq!((est.has_model, est.items, est.covers, est.speech, est.existing), (true, 3, 1, 0, 0));
        // Items with unclear content and subtitles get the start of their subtitles attached: counted in the pre-organize summary (only for the unclear one)
        core.lib.set_transcript(c, "Hi everyone, today I'll show you a scheduling app").unwrap();
        core.lib.set_transcript(a, "Copilot is your AI companion").unwrap();
        let est2 = estimate(&core).unwrap();
        assert!(est2.speech == 1 && est2.tokens > est.tokens);

        let id = core.new_task_id();
        let c2 = core.clone();
        let v = core.run_task_as(id, "categorize", "t".into(), None, |rep| async move { Ok(serde_json::to_value(propose(&c2, &rep).await?)?) }).await.unwrap();
        let p: Value = v;
        assert_eq!(p["categories"].as_array().unwrap().len(), 2);
        assert_eq!(p["total"], 3);
        assert_eq!(core.lib.categories().unwrap().0.len(), 0, "nothing is written before confirming");
        // Covers were looked at: the description is stored and searchable
        assert!(caption_of(&core, c).is_some());
        // Thinking was on when proposing categories (the effort level is only sent to DeepSeek; here just check whether temperature is present)
        assert!(seen.lock().unwrap().iter().any(|r| r["messages"][0]["content"].as_str().unwrap().starts_with("You organize") && r.get("temperature").is_none()));

        // The user renames “Tech” to “Gadgets”, then confirms
        let r = apply(&core, &[Edit { key: "n1".into(), name: Some("Gadgets".into()), desc: None, into: None, drop: false }]).unwrap();
        assert_eq!(r.categories, 2);
        let (cats, none) = core.lib.categories().unwrap();
        let tech = cats.iter().find(|c| c.name == "Gadgets").unwrap();
        assert_eq!(tech.by, "user", "a renamed category counts as the user's");
        let music = cats.iter().find(|c| c.name == "Music").unwrap();
        assert_eq!(music.by, "ai");
        let get = |id| core.lib.get(id).unwrap().unwrap();
        assert_eq!((get(a).category_id, get(a).category_by.as_str()), (Some(tech.id), "ai"));
        assert_eq!(get(b).category_id, Some(music.id));
        // c has the largest id and the fake model gave 0.2: goes to uncategorized, but counts as organized
        assert_eq!((get(c).category_id, get(c).category_by.as_str(), none), (None, "ai", 1));
        assert_eq!(get(a).ai_tags, vec!["Microsoft", "Copilot"], "tags don't repeat the category name (“Tech” was the proposal-time name; what's filtered here is the filing-time category name)");
        assert!(apply(&core, &[]).is_err(), "a confirmed result can't be used twice");

        // Newly downloaded: filed automatically into an existing category
        let d = add(&core, "Copilot on Windows", &"The new Copilot app on Windows brings AI to your desktop and files. ".repeat(2), None);
        let e = add(&core, "Introducing Windows 365", &"Windows 365 puts your Windows PC in the cloud for any device you use. ".repeat(2), None);
        on_added(&core, d);
        let t0 = std::time::Instant::now();
        while get(d).category_by.is_empty() {
            assert!(t0.elapsed() < std::time::Duration::from_secs(10), "automatic categorization didn't finish");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(get(d).category_id, None, "on its own it has the largest id, so the fake model gives 0.2");
        // “File the uncategorized items”: e hasn't been organized yet; d and c were left unfiled by the AI, so try them again
        let (filed, _) = file_items(&core, &Pick::Uncategorized, None).await.unwrap();
        assert!(filed >= 1);
        assert_eq!(get(c).category_id, Some(tech.id));
        let _ = e;
        // Items the user placed by hand are left alone
        core.lib.set_category(&[a], Some(music.id), "user").unwrap();
        file_items(&core, &Pick::Ids(vec![a]), None).await.unwrap();
        assert_eq!(get(a).category_id, Some(music.id));

        // Converted results follow their original item without asking the model
        let n_before = seen.lock().unwrap().len();
        let out = core.paths.movies.join("Meet Copilot (converted).mov");
        std::fs::write(&out, b"x").unwrap();
        let child = core.lib.add(&NewAsset { kind: "video".into(), title: "Meet Copilot (converted)".into(), path: out, parent_id: Some(a), ..Default::default() }).unwrap();
        on_added(&core, child);
        let t0 = std::time::Instant::now();
        while get(child).category_by.is_empty() {
            assert!(t0.elapsed() < std::time::Duration::from_secs(5));
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!((get(child).category_id, get(child).category_by.as_str()), (Some(music.id), "user"));
        assert_eq!(seen.lock().unwrap().len(), n_before);
    }

    /// Reorganize: user-created categories stay as they are; merges and drops follow what the user asked; categories the AI built before and didn't keep this time are deleted
    #[tokio::test]
    async fn reorganize_keeps_user_categories() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, seen) = testkit::serve(fake_model()).await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        let mine = core.lib.add_category("My favorites", "", "user").unwrap();
        let old_ai = core.lib.add_category("Old AI categories", "", "ai").unwrap();
        for i in 0..3 {
            add(&core, &format!("Copilot demo {i}"), &"A product demo of the new Copilot for work and life. ".repeat(2), None);
        }
        let x = add(&core, "Music live", &"Live music performance by a school orchestra with soloists. ".repeat(2), None);
        core.lib.set_category(&[x], Some(old_ai), "ai").unwrap();
        let rep_core = core.clone();
        let p = core.run_task("categorize", "t".into(), None, |rep| async move { Ok(serde_json::to_value(propose(&rep_core, &rep).await?)?) }).await.unwrap();
        let keys: Vec<&str> = p["categories"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
        assert!(keys.contains(&format!("e{mine}").as_str()), "the user-created category is added back: {keys:?}");
        let sys = seen.lock().unwrap().iter().find(|r| r["messages"][0]["content"].as_str().unwrap().starts_with("You organize")).unwrap()["messages"][0]["content"].as_str().unwrap().to_string();
        assert!(sys.contains(&format!("key e{mine}: My favorites")) && sys.contains("fixed"), "{sys}");
        // Merge Music into Tech
        apply(&core, &[Edit { key: "n2".into(), name: None, desc: None, into: Some("n1".into()), drop: false }]).unwrap();
        let (cats, _) = core.lib.categories().unwrap();
        let names: Vec<&str> = cats.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"My favorites") && names.contains(&"Tech") && !names.contains(&"Old AI categories") && !names.contains(&"Music"), "{names:?}");
        assert_eq!(names[0], "Tech", "the ones kept this time come first");
    }

    async fn run_propose(core: &Core) -> Result<Value> {
        let c2 = core.clone();
        core.run_task("categorize", "t".into(), None, |rep| async move { Ok(serde_json::to_value(propose(&c2, &rep).await?)?) }).await
    }

    fn sys_of(v: &Value) -> &str {
        v["messages"][0]["content"].as_str().unwrap_or("")
    }

    /// Two categories renamed to the same name: error, write nothing, and the organizing result is still there so the user can fix it and click again (no paying to organize twice)
    #[tokio::test]
    async fn apply_keeps_result_when_names_clash() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, _) = testkit::serve(fake_model()).await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        add(&core, "Meet Copilot", &"Copilot is your AI companion for work and life. ".repeat(3), None);
        add(&core, "Music video Not The End", &"Official music video by the class of 2025, recorded live. ".repeat(2), None);
        add(&core, "Copilot keynote", &"The keynote where Copilot came to every app on Windows and the web. ".repeat(2), None);
        run_propose(&core).await.unwrap();
        let same = |n: &str| Edit { key: "n1".into(), name: Some(n.into()), desc: None, into: None, drop: false };
        let e = apply(&core, &[same("Music")]).unwrap_err();
        assert!(e.to_string().contains("Music"), "{e}");
        assert_eq!(core.lib.categories().unwrap().0.len(), 0, "no category is created on error");
        assert!(core.lib.pick(&Pick::Never).unwrap().len() == 3, "no item is touched");
        // Rename and click again: the organizing result is still there
        let r = apply(&core, &[same("Gadgets")]).unwrap();
        assert_eq!(r.categories, 2);
        let names: Vec<String> = core.lib.categories().unwrap().0.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Gadgets", "Music"]);
    }

    /// After organizing started, the user (or the AI assistant) places an item by hand into a category the AI built before: at confirmation that category isn't deleted and the item stays in it
    #[tokio::test]
    async fn user_filing_during_review_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, _) = testkit::serve(fake_model()).await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        let old_ai = core.lib.add_category("Old AI categories", "", "ai").unwrap();
        let x = add(&core, "Music live", &"Live music performance by a school orchestra with soloists. ".repeat(2), None);
        add(&core, "Copilot demo", &"A product demo of the new Copilot for work and life. ".repeat(2), None);
        core.lib.set_category(&[x], Some(old_ai), "ai").unwrap();
        run_propose(&core).await.unwrap();
        // While waiting for the user to confirm
        core.lib.set_category(&[x], Some(old_ai), "user").unwrap();
        apply(&core, &[]).unwrap();
        let a = core.lib.get(x).unwrap().unwrap();
        assert_eq!((a.category_id, a.category_by.as_str()), (Some(old_ai), "user"));
        assert!(core.lib.categories().unwrap().0.iter().any(|c| c.id == old_ai), "a category holding the user's items isn't deleted");
    }

    /// The category is deleted while waiting for the model's reply: the late result isn't written, the item stays “not organized” and is filed next time (it never ends up in a category that doesn't exist)
    #[tokio::test]
    async fn stale_category_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, _) = testkit::serve(fake_model()).await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        add(&core, "Meet Copilot", &"Copilot is your AI companion for work and life. ".repeat(3), None);
        add(&core, "Music video Not The End", &"Official music video by the class of 2025, recorded live. ".repeat(2), None);
        add(&core, "Copilot keynote", &"The keynote where Copilot came to every app on Windows and the web. ".repeat(2), None);
        run_propose(&core).await.unwrap();
        apply(&core, &[]).unwrap();
        let tech = core.lib.categories().unwrap().0.into_iter().find(|c| c.name == "Tech").unwrap().id;
        // Delete it when the filing request arrives (the prompt already mentions this category)
        let c2 = core.clone();
        let (url, _) = testkit::serve(Arc::new(move |v: &Value| {
            if sys_of(v).starts_with("You file items") {
                c2.lib.delete_category(tech).unwrap();
            }
            (fake_model())(v)
        }))
        .await;
        core.patch_settings(&json!({"llmBaseUrl": url})).unwrap();
        let d = add(&core, "Copilot on Windows", &"The new Copilot app on Windows brings AI to your desktop and files. ".repeat(2), None);
        let e = add(&core, "Introducing Windows 365", &"Windows 365 puts your Windows PC in the cloud for any device you use. ".repeat(2), None);
        let (filed, _) = file_items(&core, &Pick::Ids(vec![d, e]), None).await.unwrap();
        assert_eq!(filed, 0);
        let get = |id| core.lib.get(id).unwrap().unwrap();
        assert_eq!((get(d).category_id, get(d).category_by.as_str()), (None, ""), "the target category is gone: write nothing, file it next time");
        assert_eq!(get(e).category_by, "ai", "answering “none of them fit” is still recorded");
        assert!(core.lib.set_category(&[d], Some(tech), "user").is_err(), "filing into a category that doesn't exist: error");
    }

    /// The model's JSON has no items: ask once more, and if it's still wrong fail without touching the existing categories and AI tags;
    /// the model left one item out: that one stays, the rest are written; a same-name category from a reorganize reuses the old one (id unchanged)
    #[tokio::test]
    async fn bad_or_partial_replies_keep_existing() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, _) = testkit::serve(fake_model()).await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        let a = add(&core, "Meet Copilot", &"Copilot is your AI companion for work and life. ".repeat(3), None);
        let b = add(&core, "Music video Not The End", &"Official music video by the class of 2025, recorded live. ".repeat(2), None);
        add(&core, "Copilot keynote", &"The keynote where Copilot came to every app on Windows and the web. ".repeat(2), None);
        run_propose(&core).await.unwrap();
        apply(&core, &[]).unwrap();
        let state = |id| {
            let x = core.lib.get(id).unwrap().unwrap();
            (x.category_id, x.ai_tags)
        };
        let (sa, sb) = (state(a), state(b));
        assert!(sa.0.is_some() && !sa.1.is_empty());

        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n = calls.clone();
        let (bad, _) = testkit::serve(Arc::new(move |v: &Value| {
            if sys_of(v).starts_with("You file items") {
                n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return (200, "{\"error\": \"could not classify these items\"}".into());
            }
            (fake_model())(v)
        }))
        .await;
        core.patch_settings(&json!({"llmBaseUrl": bad})).unwrap();
        assert!(run_propose(&core).await.is_err());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2, "ask once more when the reply is off-topic");
        assert!(apply(&core, &[]).is_err(), "a failed organize run leaves no result to use");
        assert!(file_items(&core, &Pick::Ids(vec![a]), None).await.is_err());
        assert_eq!((state(a), state(b)), (sa.clone(), sb.clone()), "the existing categories and AI tags are all still there");

        // Leave out a: a stays, b is written as usual
        let (partial, _) = testkit::serve(Arc::new(move |v: &Value| {
            let (code, text) = (fake_model())(v);
            if !sys_of(v).starts_with("You file items") {
                return (code, text);
            }
            let mut r: Value = serde_json::from_str(&text).unwrap();
            r["items"].as_array_mut().unwrap().retain(|x| x["id"] != a);
            (code, r.to_string())
        }))
        .await;
        core.patch_settings(&json!({"llmBaseUrl": partial})).unwrap();
        core.lib.set_ai_tags(b, &["Old tag".into()]).unwrap();
        run_propose(&core).await.unwrap();
        apply(&core, &[]).unwrap();
        assert_eq!(state(a), sa, "an item the model left out isn't touched: its category (a same-name category reuses the old one) and AI tags are still there");
        assert_eq!(state(b), sb, "what was answered is written as usual (back to this run's tags)");
    }

    /// The model gives more categories than the prompt asked for: keep only the first ones (at most 3 when there are very few items)
    #[tokio::test]
    async fn category_count_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, _) = testkit::serve(Arc::new(|v: &Value| {
            if sys_of(v).starts_with("You organize") {
                let cats: Vec<Value> = (1..=6).map(|i| json!({"key": format!("n{i}"), "name": format!("Category {i}"), "desc": ""})).collect();
                return (200, json!({"categories": cats}).to_string());
            }
            (fake_model())(v)
        }))
        .await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        for i in 0..5 {
            add(&core, &format!("Copilot demo {i}"), &"A product demo of the new Copilot for work and life. ".repeat(2), None);
        }
        let p = run_propose(&core).await.unwrap();
        let names: Vec<&str> = p["categories"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Category 1", "Category 2", "Category 3"]);
    }

    /// A reorganize's category reply is off-topic: treat it as a failure, it can't end up with only the user's categories (confirming would delete everything the AI built before)
    #[tokio::test]
    async fn bad_taxonomy_reply_fails() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let (url, _) = testkit::serve(Arc::new(|v: &Value| {
            if sys_of(v).starts_with("You organize") {
                return (200, "{\"error\": \"too few items\"}".into());
            }
            (fake_model())(v)
        }))
        .await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "fake"})).unwrap();
        core.lib.add_category("My favorites", "", "user").unwrap();
        add(&core, "Copilot demo", &"A product demo of the new Copilot for work and life. ".repeat(2), None);
        let e = run_propose(&core).await.unwrap_err();
        assert!(e.to_string().contains("format"), "{e}");
    }

    /// The address changes to a different host: the old key doesn't follow it (connection tests and automatic categorization won't send it to the new address); a path or model change on the same host is fine
    #[tokio::test]
    async fn key_does_not_follow_a_new_host() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let key = |c: &Core| c.settings().llm_api_key;
        // Fill in the key first, choose the service second: the first address fill isn't a switch
        core.patch_settings(&json!({"llmApiKey": "sk-first"})).unwrap();
        core.patch_settings(&json!({"llmBaseUrl": "https://api.deepseek.com", "llmModel": "deepseek-flash"})).unwrap();
        assert_eq!(key(&core), "sk-first");
        core.patch_settings(&json!({"llmBaseUrl": "https://API.deepseek.com:443/v1/"})).unwrap();
        core.patch_settings(&json!({"llmModel": "deepseek-pro"})).unwrap();
        assert_eq!(key(&core), "sk-first", "same host: scheme, host and port all match");
        let s = core.patch_settings(&json!({"llmBaseUrl": "https://api.openai.com/v1", "llmModel": "gpt-5-mini"})).unwrap();
        assert_eq!((key(&core).as_str(), s.llm_key_hint.as_str()), ("", ""), "switched hosts: the key is cleared and the field in the app goes empty");
        core.patch_settings(&json!({"llmBaseUrl": "http://localhost:11434/v1", "llmApiKey": "sk-new"})).unwrap();
        assert_eq!(key(&core), "sk-new", "a new key filled in along with the new address: use the new one");
        assert_eq!(crate::Settings::load(&core.paths.settings()).llm_api_key, "sk-new");
    }

    /// No model set up: say so clearly; the model returns 400 for images: record llmVision = no and send text only this time
    #[test]
    fn range_follows_library_size() {
        assert_eq!(category_range(8), (2, 3));
        assert_eq!(category_range(20), (3, 3));
        assert_eq!(category_range(45), (3, 6));
        assert_eq!(category_range(128), (3, 8));
        assert_eq!(category_range(5000), (3, 8));
    }

    #[tokio::test]
    async fn no_model_and_no_vision() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        add(&core, "a", "", None);
        let c2 = core.clone();
        let e = core.run_task("categorize", "t".into(), None, |rep| async move { Ok(serde_json::to_value(propose(&c2, &rep).await?)?) }).await.unwrap_err();
        assert!(e.to_string().starts_with("NO_MODEL"), "{e}");

        let (url, _) = testkit::serve(Arc::new(|v: &Value| {
            if v["messages"][1]["content"].is_array() {
                (400, "{\"error\": \"image input not supported\"}".into())
            } else {
                (fake_model())(v)
            }
        }))
        .await;
        core.patch_settings(&json!({"llmBaseUrl": url, "llmModel": "text-only"})).unwrap();
        let thumb = dir.path().join("t.jpg");
        std::fs::write(&thumb, b"\xff\xd8\xff").unwrap();
        add(&core, "Home / X", "", Some(thumb));
        let c2 = core.clone();
        core.run_task("categorize", "t".into(), None, |rep| async move { Ok(serde_json::to_value(propose(&c2, &rep).await?)?) }).await.unwrap();
        assert_eq!(core.settings().llm_vision, "no");
        assert_eq!(estimate(&core).unwrap().covers, 0, "covers aren't counted once the model can't see images");
    }
}
