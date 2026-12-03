//! Library: SQLite + FTS5.
//!
//! Items are added automatically when a download finishes; the metadata comes straight from the download stage (title, description, source page), with nothing extra computed.
//! Full-text search covers titles, descriptions, tags, source sites and subtitle text; the search box in the app and the agent's
//! `library_query` use the same query.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS assets (
  id           INTEGER PRIMARY KEY,
  kind         TEXT NOT NULL,              -- video / audio / image / page (web page saved by the extension) / site (whole site cloned by the extension) / subtitle / other
  title        TEXT NOT NULL,
  description  TEXT NOT NULL DEFAULT '',
  source_url   TEXT NOT NULL DEFAULT '',   -- download link
  page_url     TEXT NOT NULL DEFAULT '',   -- source page
  site         TEXT NOT NULL DEFAULT '',   -- YouTube / blender.org …
  uploader     TEXT NOT NULL DEFAULT '',
  path         TEXT NOT NULL UNIQUE,
  format       TEXT NOT NULL DEFAULT '',
  width        INTEGER,
  height       INTEGER,
  duration     REAL,
  size         INTEGER NOT NULL DEFAULT 0,
  thumb        TEXT,
  transcript   TEXT NOT NULL DEFAULT '',   -- subtitles or recognized text, included in full-text search
  parent_id    INTEGER REFERENCES assets(id) ON DELETE SET NULL,  -- converts/trims point at the original item
  created_at   INTEGER NOT NULL
  -- columns added later are added in migrate() (also added when an old library is opened): live, category_id, category_by
);
CREATE INDEX IF NOT EXISTS assets_created ON assets(created_at DESC);
CREATE INDEX IF NOT EXISTS assets_kind ON assets(kind);
CREATE INDEX IF NOT EXISTS assets_site ON assets(site);
CREATE TABLE IF NOT EXISTS tags (
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  tag      TEXT NOT NULL,
  PRIMARY KEY (asset_id, tag)
  -- columns added later: by (user = added by the user / ai = added by the AI)
);
-- Categories (each item is in at most one): proposed by the AI while organizing and confirmed by the user, or created by the user (categorize.rs).
-- ids are never reused (AUTOINCREMENT): if a category is deleted while waiting for the model's reply and a new one is created, a late result never lands in the new one
CREATE TABLE IF NOT EXISTS categories (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  name        TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',   -- one-sentence description, shown in the app and written into the prompt sent to the model
  sort        INTEGER NOT NULL DEFAULT 0,
  by          TEXT NOT NULL DEFAULT 'user', -- ai: created while the AI organized (may be replaced on a reorganize) / user: created by the user (untouched)
  created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS tags_tag ON tags(tag);
CREATE VIRTUAL TABLE IF NOT EXISTS assets_fts USING fts5(
  title, description, tags, site, transcript,
  tokenize = 'trigram'
);
-- Small pieces of data cached per item (site subtitle lists etc.), deleted together with the item
CREATE TABLE IF NOT EXISTS asset_cache (
  asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
  key      TEXT NOT NULL,
  value    TEXT NOT NULL,
  at       INTEGER NOT NULL,
  PRIMARY KEY (asset_id, key)
);
CREATE TABLE IF NOT EXISTS agent_calls (
  id        INTEGER PRIMARY KEY,
  at        INTEGER NOT NULL,
  client    TEXT NOT NULL,
  tool      TEXT NOT NULL,
  args      TEXT NOT NULL,
  status    TEXT NOT NULL,     -- run / ok / err
  result    TEXT,
  ms        INTEGER
);
-- Screen recordings made through the external recorder app (Capptivo sidecar, recorder.rs):
-- metadata about the file plus a link to the library asset it was imported as
CREATE TABLE IF NOT EXISTS screen_recordings (
  id           INTEGER PRIMARY KEY,
  path         TEXT NOT NULL UNIQUE,
  asset_id     INTEGER,                     -- assets.id after import; NULL until imported
  title        TEXT NOT NULL DEFAULT '',
  started_at   INTEGER NOT NULL,
  duration_ms  INTEGER NOT NULL DEFAULT 0,
  bytes        INTEGER NOT NULL DEFAULT 0
);
"#;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Asset {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub desc: String,
    pub url: String,
    pub page: String,
    /// Source site, the `src` from the design mock
    pub src: String,
    pub uploader: String,
    pub path: PathBuf,
    pub fmt: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(rename = "durS")]
    pub duration: Option<f64>,
    pub bytes: u64,
    pub thumb: Option<PathBuf>,
    pub tags: Vec<String>,
    pub created_at: i64,
    pub parent_id: Option<i64>,
    pub has_transcript: bool,
    /// Recorded from a live stream (and its converts/trims): not counted when checking “already downloaded” by link
    pub live: bool,
    /// Category (categories.id), none means “uncategorized”
    pub category_id: Option<i64>,
    /// Who set the category: empty = not organized yet / ai / user (placed by hand, the AI leaves it alone; placing into “uncategorized” counts too)
    pub category_by: String,
    /// Which of `tags` were added by the AI (shown differently in the app, can be cleared together)
    pub ai_tags: Vec<String>,
    /// The file is a screen recording managed by the recorder (a `screen_recordings`
    /// row links to it by asset_id or by path). Computed in `row`, not a column.
    /// Serialized as `isRecording` to match the camelCase fields the UI already reads.
    #[serde(rename = "isRecording", skip_deserializing, default)]
    pub is_recording: bool,
    /// The recording project indexes a camera track (project.json
    /// `files.camera` / `camera.mp4` sibling). Computed in `row`, recordings
    /// only — serialized `hasCamera`.
    #[serde(rename = "hasCamera", skip_deserializing, default)]
    pub has_camera: bool,
    // ---- Derived fields for display ----
    pub res: String,
    pub dur: String,
    pub size: String,
    pub when: String,
    pub day: i64,
    pub exists: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct NewAsset {
    pub kind: String,
    pub title: String,
    pub description: String,
    pub source_url: String,
    pub page_url: String,
    pub site: String,
    pub uploader: String,
    pub path: PathBuf,
    pub format: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub size: u64,
    pub thumb: Option<PathBuf>,
    pub tags: Vec<String>,
    pub parent_id: Option<i64>,
    /// Recorded from a live stream: each recording of the same live link is different content, so the extension and the AI assistant skip it when checking “already downloaded” (`find_by_url`)
    pub live: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Query {
    /// Keywords: title, description, tags, source, subtitle text (the AI assistant often writes keyword / query, accepted too)
    #[serde(alias = "keyword", alias = "query")]
    pub q: Option<String>,
    /// video / audio / image / page / site; web is page and site together
    #[serde(alias = "type")]
    pub kind: Option<String>,
    /// Source site, such as YouTube
    #[serde(alias = "source")]
    pub site: Option<String>,
    /// Format, such as MP4
    pub format: Option<String>,
    /// Within the last N days
    pub days: Option<i64>,
    /// ISO date YYYY-MM-DD, downloaded no earlier than
    pub since: Option<String>,
    pub tags: Vec<String>,
    /// Filter by category (the app uses the id): 0 = uncategorized
    #[serde(alias = "category_id")]
    pub cat: Option<i64>,
    /// Filter by category name (the AI assistant uses the name)
    pub category: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// A category and how many items it holds
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub desc: String,
    pub sort: i64,
    /// ai / user
    pub by: String,
    pub count: u64,
}

/// Which items to pick when organizing
#[derive(Debug, Clone)]
pub enum Pick {
    /// Ones the user hasn't filed by hand (reorganize)
    NotByUser,
    /// Uncategorized and not placed into uncategorized by the user's own hand
    Uncategorized,
    /// Not organized yet (newly downloaded, or missed last time)
    Never,
    Ids(Vec<i64>),
}

pub fn human_size(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        // The decimal point follows the interface language (German, French and Spanish use a comma)
        format!("{} GB", crate::i18n::decimal(b / 1e9, 2))
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{b} B")
    }
}

pub struct Library {
    /// pub(crate): recorder.rs keeps its own table (screen_recordings) on the same connection
    pub(crate) db: Mutex<Connection>,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path).with_context(|| crate::tr!("Couldn't open the library: {path}", path = path.display()))?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(SCHEMA)?;
        Self::migrate(&db)?;
        Ok(Library { db: Mutex::new(db) })
    }

    pub fn memory() -> Result<Self> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(SCHEMA)?;
        Self::migrate(&db)?;
        Ok(Library { db: Mutex::new(db) })
    }

    /// Columns added later: add them if missing (both the September first-version libraries and freshly created ones go through here).
    /// All new columns have defaults, so an older NexusVL can still read and write them (the old version's INSERT names its columns and reads by column name, so extra columns don't get in the way)
    fn migrate(db: &Connection) -> Result<()> {
        let has = |col: &str| -> Result<bool> {
            let mut st = db.prepare("SELECT 1 FROM pragma_table_info('assets') WHERE name = ?1")?;
            Ok(st.exists([col])?)
        };
        // When two processes open it and add the column at the same time, the later one reports “column already exists”; just check again that it's there
        let add = |table: &str, col: &str, ddl: &str| -> Result<()> {
            let has = |c: &str| -> Result<bool> {
                let mut st = db.prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?;
                Ok(st.exists([c])?)
            };
            if !has(col)? {
                if let Err(e) = db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {ddl}")) {
                    if !has(col)? {
                        return Err(e).context(format!("ALTER TABLE {table} ADD COLUMN {col}"));
                    }
                }
            }
            Ok(())
        };
        // live: recorded from a live stream (1)
        if !has("live")? {
            if let Err(e) = db.execute_batch("ALTER TABLE assets ADD COLUMN live INTEGER NOT NULL DEFAULT 0") {
                if !has("live")? {
                    return Err(e).context(crate::tr!("Couldn't add the live column to the library"));
                }
            }
        }
        // Categories (2026-11-28): no foreign key; deleting a category moves its items back to uncategorized on its own (delete_category)
        add("assets", "category_id", "category_id INTEGER")?;
        add("assets", "category_by", "category_by TEXT NOT NULL DEFAULT ''")?;
        add("tags", "by", "by TEXT NOT NULL DEFAULT 'user'")?;
        db.execute_batch("CREATE INDEX IF NOT EXISTS assets_category ON assets(category_id)")?;
        Ok(())
    }

    /// The “tags” column of full-text search also holds category names and the one-sentence cover description the AI wrote (asset_cache's ai_caption): so searching “design reference” or “schedule” finds them
    fn reindex(db: &Connection, id: i64) -> Result<()> {
        db.execute("DELETE FROM assets_fts WHERE rowid = ?1", [id])?;
        db.execute(
            "INSERT INTO assets_fts(rowid, title, description, tags, site, transcript)
             SELECT a.id, a.title, a.description,
                    trim(COALESCE((SELECT group_concat(tag, ' ') FROM tags WHERE asset_id = a.id), '') || ' ' ||
                         COALESCE((SELECT name FROM categories WHERE id = a.category_id), '') || ' ' ||
                         COALESCE((SELECT value FROM asset_cache WHERE asset_id = a.id AND key = 'ai_caption'), '')),
                    a.site, a.transcript
             FROM assets a WHERE a.id = ?1",
            [id],
        )?;
        Ok(())
    }

    pub fn add(&self, a: &NewAsset) -> Result<i64> {
        let db = self.db.lock().unwrap();
        let now = crate::util::now_ms();
        let path = a.path.display().to_string();
        // Downloading the same path again: update the metadata, keep the original id and tags
        let existing: Option<i64> = db.query_row("SELECT id FROM assets WHERE path = ?1", [&path], |r| r.get(0)).optional()?;
        let id = if let Some(id) = existing {
            db.execute(
                "UPDATE assets SET kind=?2, title=?3, description=?4, source_url=?5, page_url=?6, site=?7, uploader=?8, format=?9,
                 width=?10, height=?11, duration=?12, size=?13, thumb=?14, created_at=?15, live=?16 WHERE id=?1",
                params![id, a.kind, a.title, a.description, a.source_url, a.page_url, a.site, a.uploader, a.format, a.width, a.height, a.duration, a.size as i64, a.thumb.as_ref().map(|p| p.display().to_string()), now, a.live],
            )?;
            id
        } else {
            db.execute(
                "INSERT INTO assets(kind,title,description,source_url,page_url,site,uploader,path,format,width,height,duration,size,thumb,parent_id,created_at,live)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                params![a.kind, a.title, a.description, a.source_url, a.page_url, a.site, a.uploader, path, a.format, a.width, a.height, a.duration, a.size as i64, a.thumb.as_ref().map(|p| p.display().to_string()), a.parent_id, now, a.live],
            )?;
            db.last_insert_rowid()
        };
        for t in &a.tags {
            db.execute("INSERT OR IGNORE INTO tags(asset_id, tag) VALUES (?1, ?2)", params![id, t.trim()])?;
        }
        Self::reindex(&db, id)?;
        Ok(id)
    }

    pub fn set_transcript(&self, id: i64, text: &str) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("UPDATE assets SET transcript = ?2 WHERE id = ?1", params![id, text])?;
        Self::reindex(&db, id)
    }

    pub fn add_tags(&self, id: i64, tags: &[String]) -> Result<Vec<String>> {
        let db = self.db.lock().unwrap();
        for t in tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            // A tag the AI added and the user adds again becomes the user's (kept when AI tags are cleared)
            db.execute("INSERT INTO tags(asset_id, tag, by) VALUES (?1, ?2, 'user') ON CONFLICT(asset_id, tag) DO UPDATE SET by = 'user'", params![id, t])?;
        }
        Self::reindex(&db, id)?;
        Self::tags_of(&db, id)
    }

    pub fn remove_tag(&self, id: i64, tag: &str) -> Result<Vec<String>> {
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM tags WHERE asset_id = ?1 AND tag = ?2", params![id, tag])?;
        Self::reindex(&db, id)?;
        Self::tags_of(&db, id)
    }

    pub fn set_path(&self, id: i64, p: &Path) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("UPDATE assets SET path = ?2 WHERE id = ?1", params![id, p.display().to_string()])?;
        Ok(())
    }

    pub fn remove(&self, id: i64) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM assets WHERE id = ?1", [id])?;
        db.execute("DELETE FROM assets_fts WHERE rowid = ?1", [id])?;
        Ok(())
    }

    fn ai_tags_of(db: &Connection, id: i64) -> Result<Vec<String>> {
        let mut st = db.prepare_cached("SELECT tag FROM tags WHERE asset_id = ?1 AND by = 'ai' ORDER BY rowid")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(v)
    }

    fn tags_of(db: &Connection, id: i64) -> Result<Vec<String>> {
        let mut st = db.prepare_cached("SELECT tag FROM tags WHERE asset_id = ?1 ORDER BY rowid")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(v)
    }

    fn row(db: &Connection, r: &rusqlite::Row) -> rusqlite::Result<Asset> {
        let id: i64 = r.get("id")?;
        let path: String = r.get("path")?;
        let path = PathBuf::from(path);
        let w: Option<u32> = r.get("width")?;
        let h: Option<u32> = r.get("height")?;
        let dur: Option<f64> = r.get("duration")?;
        let size: i64 = r.get("size")?;
        let created: i64 = r.get("created_at")?;
        let transcript: String = r.get("transcript")?;
        let day = (crate::util::now_ms() - created).max(0) / 86_400_000;
        let is_recording = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM screen_recordings WHERE asset_id = ?1 OR path = ?2)",
                rusqlite::params![id, path.display().to_string()],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false);
        // W-REC-PROJ-INDEX: recordings inside a project dir report the
        // manifest's freshest title/duration/size plus camera + thumbnail
        // flags; flat recordings keep the stored asset row untouched.
        let pidx = if is_recording { crate::recorder::project_index(&path) } else { None };
        let title: String = pidx.as_ref().and_then(|i| i.title.clone()).unwrap_or_else(|| r.get("title").unwrap_or_default());
        let duration: Option<f64> = pidx
            .as_ref()
            .and_then(|i| i.duration_ms)
            .map(|ms| ms as f64 / 1000.0)
            .or_else(|| dur);
        let bytes: u64 = if pidx.is_some() {
            std::fs::metadata(&path).map(|m| m.len()).unwrap_or(size as u64)
        } else {
            size as u64
        };
        let thumb: Option<PathBuf> = r
            .get::<_, Option<String>>("thumb")?
            .map(PathBuf::from)
            .or_else(|| pidx.as_ref().and_then(|i| i.thumbnail.clone()));
        Ok(Asset {
            id,
            kind: r.get("kind")?,
            title,
            desc: r.get("description")?,
            url: r.get("source_url")?,
            page: r.get("page_url")?,
            src: r.get("site")?,
            uploader: r.get("uploader")?,
            fmt: r.get("format")?,
            width: w,
            height: h,
            duration,
            bytes,
            thumb,
            tags: Self::tags_of(db, id).unwrap_or_default(),
            created_at: created,
            parent_id: r.get("parent_id")?,
            has_transcript: !transcript.is_empty(),
            live: r.get::<_, Option<i64>>("live").ok().flatten().unwrap_or(0) != 0,
            category_id: r.get::<_, Option<i64>>("category_id").ok().flatten(),
            category_by: r.get::<_, Option<String>>("category_by").ok().flatten().unwrap_or_default(),
            ai_tags: Self::ai_tags_of(db, id).unwrap_or_default(),
            is_recording,
            has_camera: pidx.as_ref().map(|i| i.has_camera).unwrap_or(false),
            res: match (w, h) {
                (Some(w), Some(h)) => format!("{w}×{h}"),
                _ => "—".into(),
            },
            dur: duration.map(crate::util::clock).unwrap_or_default(),
            size: human_size(bytes),
            when: crate::util::when(created),
            day,
            exists: path.exists(),
            path,
        })
    }

    pub fn get(&self, id: i64) -> Result<Option<Asset>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare_cached("SELECT * FROM assets WHERE id = ?1")?;
        Ok(st.query_row([id], |r| Self::row(&db, r)).optional()?)
    }

    pub fn by_path(&self, p: &Path) -> Result<Option<Asset>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare_cached("SELECT * FROM assets WHERE path = ?1")?;
        Ok(st.query_row([p.display().to_string()], |r| Self::row(&db, r)).optional()?)
    }

    pub fn transcript(&self, id: i64) -> Result<String> {
        let db = self.db.lock().unwrap();
        Ok(db.query_row("SELECT transcript FROM assets WHERE id = ?1", [id], |r| r.get(0))?)
    }

    pub fn query(&self, q: &Query) -> Result<(Vec<Asset>, u64)> {
        let db = self.db.lock().unwrap();
        let mut sql = String::from(" FROM assets a WHERE 1=1");
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![];
        if let Some(text) = q.q.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            // trigram tokenization needs at least 3 characters; short words fall back to LIKE
            if text.chars().count() >= 3 {
                sql.push_str(" AND a.id IN (SELECT rowid FROM assets_fts WHERE assets_fts MATCH ?)");
                args.push(Box::new(format!("\"{}\"", text.replace('"', "\"\""))));
            } else {
                sql.push_str(
                    " AND (a.title LIKE ? OR a.description LIKE ? OR a.site LIKE ? OR a.id IN (SELECT asset_id FROM tags WHERE tag LIKE ?)
                      OR a.category_id IN (SELECT id FROM categories WHERE name LIKE ?) OR a.id IN (SELECT asset_id FROM asset_cache WHERE key = 'ai_caption' AND value LIKE ?))",
                );
                let like = format!("%{text}%");
                for _ in 0..6 {
                    args.push(Box::new(like.clone()));
                }
            }
        }
        // web: web pages saved by the extension (page) and whole sites cloned by it (site), together
        if let Some(k) = &q.kind {
            if k == "web" {
                sql.push_str(" AND a.kind IN ('page', 'site')");
            } else if k == "recording" {
                // M4: screen recordings stay kind='video' in assets; the link lives in
                // screen_recordings (asset_id, with path as the fallback for unlinked rows)
                sql.push_str(" AND (a.id IN (SELECT asset_id FROM screen_recordings WHERE asset_id IS NOT NULL) OR a.path IN (SELECT path FROM screen_recordings))");
            } else {
                sql.push_str(" AND a.kind = ?");
                args.push(Box::new(k.clone()));
            }
        }
        if let Some(s) = &q.site {
            sql.push_str(" AND lower(a.site) = lower(?)");
            args.push(Box::new(s.clone()));
        }
        if let Some(f) = &q.format {
            sql.push_str(" AND upper(a.format) = upper(?)");
            args.push(Box::new(f.clone()));
        }
        if let Some(d) = q.days {
            sql.push_str(" AND a.created_at >= ?");
            args.push(Box::new(crate::util::now_ms() - d * 86_400_000));
        }
        if let Some(s) = &q.since {
            if let Ok(d) = time::Date::parse(s, &time::macros::format_description!("[year]-[month]-[day]")) {
                let ts = d.midnight().assume_utc().unix_timestamp() * 1000;
                sql.push_str(" AND a.created_at >= ?");
                args.push(Box::new(ts));
            }
        }
        for t in &q.tags {
            sql.push_str(" AND a.id IN (SELECT asset_id FROM tags WHERE tag = ?)");
            args.push(Box::new(t.clone()));
        }
        match q.cat {
            Some(0) => sql.push_str(" AND a.category_id IS NULL"),
            Some(c) => {
                sql.push_str(" AND a.category_id = ?");
                args.push(Box::new(c));
            }
            None => {}
        }
        if let Some(name) = q.category.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            sql.push_str(" AND a.category_id IN (SELECT id FROM categories WHERE lower(name) = lower(?))");
            args.push(Box::new(name.to_string()));
        }
        let total: u64 = {
            let mut st = db.prepare(&format!("SELECT count(*){sql}"))?;
            st.query_row(rusqlite::params_from_iter(args.iter().map(|b| b.as_ref())), |r| r.get::<_, i64>(0))? as u64
        };
        sql.push_str(" ORDER BY a.created_at DESC LIMIT ? OFFSET ?");
        args.push(Box::new(q.limit.unwrap_or(200).min(1000)));
        args.push(Box::new(q.offset.unwrap_or(0)));
        let mut st = db.prepare(&format!("SELECT a.*{sql}"))?;
        let rows = st.query_map(rusqlite::params_from_iter(args.iter().map(|b| b.as_ref())), |r| Self::row(&db, r))?;
        Ok((rows.collect::<rusqlite::Result<Vec<_>>>()?, total))
    }

    /// The “source” buttons on the filter bar
    pub fn sites(&self) -> Result<Vec<(String, u64)>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare("SELECT site, count(*) FROM assets WHERE site != '' GROUP BY site ORDER BY count(*) DESC")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// The “tags” on the filter bar, sorted by how often they're used
    pub fn tags(&self) -> Result<Vec<(String, u64)>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare("SELECT tag, count(*) FROM tags GROUP BY tag ORDER BY count(*) DESC, tag")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Read the cache: returns (content, written-at ms)
    pub fn cache_get(&self, id: i64, key: &str) -> Result<Option<(String, i64)>> {
        let db = self.db.lock().unwrap();
        Ok(db.query_row("SELECT value, at FROM asset_cache WHERE asset_id = ?1 AND key = ?2", params![id, key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    pub fn cache_set(&self, id: i64, key: &str, value: &str) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("INSERT OR REPLACE INTO asset_cache(asset_id, key, value, at) VALUES (?1, ?2, ?3, ?4)", params![id, key, value, crate::util::now_ms()])?;
        Ok(())
    }

    pub fn count(&self) -> Result<u64> {
        let db = self.db.lock().unwrap();
        Ok(db.query_row("SELECT count(*) FROM assets", [], |r| r.get::<_, i64>(0))? as u64)
    }

    // ---- Categories ----
    // Reads and writes all go through `Tx` (the same connection); the shorthands below each do one thing in a transaction of their own.
    // To make several things succeed or fail together (confirming “Organize with AI”), use `write`.

    /// A group of changes in one transaction, all rolled back if anything fails in between (when confirming “Organize with AI”: create, delete, place and tag, see categorize.rs).
    /// IMMEDIATE: takes the write lock right away, so when the command line and MCP processes are writing at the same time, what's read is the same state that's written
    pub fn write<T>(&self, f: impl FnOnce(&Tx<'_>) -> Result<T>) -> Result<T> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let r = f(&Tx { db: &tx })?;
        tx.commit()?;
        Ok(r)
    }

    /// All categories (in order), each with its item count; the second value is the uncategorized count
    pub fn categories(&self) -> Result<(Vec<Category>, u64)> {
        let db = self.db.lock().unwrap();
        Tx { db: &db }.categories()
    }

    /// Create a category; reuse an existing one with the same name (case-insensitive). Returns the id
    pub fn add_category(&self, name: &str, desc: &str, by: &str) -> Result<i64> {
        self.write(|t| t.add_category(name, desc, by))
    }

    /// Rename or change the description (None leaves it). A category the user changed counts as the user's and is kept on future reorganizes
    pub fn update_category(&self, id: i64, name: Option<&str>, desc: Option<&str>, by: Option<&str>) -> Result<()> {
        self.write(|t| t.update_category(id, name, desc, by))
    }

    /// Delete a category, moving its items back to uncategorized (whoever placed them is still recorded: items the user placed by hand aren't taken away by automatic sorting)
    pub fn delete_category(&self, id: i64) -> Result<()> {
        self.write(|t| t.delete_category(id))
    }

    /// Merge from into into: move its items over and delete from
    pub fn merge_category(&self, from: i64, into: i64) -> Result<()> {
        self.write(|t| t.merge_category(from, into))
    }

    /// Order by the given order (anything not listed goes after)
    pub fn reorder_categories(&self, ids: &[i64]) -> Result<()> {
        self.write(|t| t.reorder_categories(ids))
    }

    /// Place into a category (None = uncategorized). by: user = placed by hand / ai. Errors if the category is gone, placing nothing
    pub fn set_category(&self, ids: &[i64], cat: Option<i64>, by: &str) -> Result<()> {
        self.write(|t| t.set_category(ids, cat, by))
    }

    /// Replace the AI tags on this item (the user's stay; ones with the user's name aren't added again)
    pub fn set_ai_tags(&self, id: i64, tags: &[String]) -> Result<()> {
        self.write(|t| t.set_ai_tags(id, tags))
    }

    /// Clear every AI tag, returning how many were cleared
    pub fn clear_ai_tags(&self) -> Result<u64> {
        let db = self.db.lock().unwrap();
        let ids: Vec<i64> = db.prepare("SELECT DISTINCT asset_id FROM tags WHERE by = 'ai'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let n = db.execute("DELETE FROM tags WHERE by = 'ai'", [])?;
        for id in ids {
            Self::reindex(&db, id)?;
        }
        Ok(n as u64)
    }

    /// Items to look at when organizing (newest first)
    pub fn pick(&self, p: &Pick) -> Result<Vec<Asset>> {
        let db = self.db.lock().unwrap();
        let (cond, ids): (&str, Vec<i64>) = match p {
            Pick::NotByUser => ("category_by != 'user'", vec![]),
            Pick::Uncategorized => ("category_id IS NULL AND category_by != 'user'", vec![]),
            Pick::Never => ("category_by = ''", vec![]),
            Pick::Ids(v) => ("1=1", v.clone()),
        };
        let mut out = vec![];
        if let Pick::Ids(_) = p {
            let mut st = db.prepare_cached("SELECT * FROM assets WHERE id = ?1")?;
            for id in ids {
                if let Some(a) = st.query_row([id], |r| Self::row(&db, r)).optional()? {
                    out.push(a);
                }
            }
            return Ok(out);
        }
        let mut st = db.prepare(&format!("SELECT * FROM assets WHERE {cond} ORDER BY created_at DESC"))?;
        let v = st.query_map([], |r| Self::row(&db, r))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// The most recent items the user placed into categories by hand: passed into the prompt as examples
    pub fn user_examples(&self, limit: u32) -> Result<Vec<(Asset, String)>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare(
            "SELECT a.*, c.name AS cat_name FROM assets a JOIN categories c ON c.id = a.category_id WHERE a.category_by = 'user' ORDER BY a.created_at DESC LIMIT ?1",
        )?;
        let v = st.query_map([limit], |r| Ok((Self::row(&db, r)?, r.get::<_, String>("cat_name")?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Items the user has filed by hand: (asset id, category id, None when placed into uncategorized)
    pub fn user_filed(&self) -> Result<Vec<(i64, Option<i64>)>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare_cached("SELECT id, category_id FROM assets WHERE category_by = 'user'")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Write the cache and update full-text search (the cover description the AI wrote must be searchable too)
    pub fn cache_set_indexed(&self, id: i64, key: &str, value: &str) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("INSERT OR REPLACE INTO asset_cache(asset_id, key, value, at) VALUES (?1, ?2, ?3, ?4)", params![id, key, value, crate::util::now_ms()])?;
        Self::reindex(&db, id)
    }

    // ---- Agent call records ----
    pub fn call_start(&self, client: &str, tool: &str, args: &serde_json::Value) -> Result<i64> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO agent_calls(at, client, tool, args, status) VALUES (?1, ?2, ?3, ?4, 'run')",
            params![crate::util::now_ms(), client, tool, args.to_string()],
        )?;
        let id = db.last_insert_rowid();
        // Keep only the most recent 500
        db.execute("DELETE FROM agent_calls WHERE id <= ?1 - 500", [id])?;
        Ok(id)
    }

    /// Calls that hadn't finished at the last exit are marked as errored, so the log doesn't spin forever
    pub fn interrupt_running_calls(&self) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute(
            "UPDATE agent_calls SET status = 'err', result = ?1 WHERE status = 'run'",
            params![serde_json::json!({"error": "INTERRUPTED", "message": crate::tr!("NexusVL was closed before this call finished")}).to_string()],
        )?;
        Ok(())
    }

    pub fn call_end(&self, id: i64, ok: bool, result: &serde_json::Value, ms: i64) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("UPDATE agent_calls SET status = ?2, result = ?3, ms = ?4 WHERE id = ?1", params![id, if ok { "ok" } else { "err" }, result.to_string(), ms])?;
        Ok(())
    }

    pub fn calls(&self, limit: u32) -> Result<Vec<crate::agent::CallRecord>> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare("SELECT id, at, client, tool, args, status, result, ms FROM agent_calls ORDER BY id DESC LIMIT ?1")?;
        let v = st
            .query_map([limit], |r| {
                Ok(crate::agent::CallRecord {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    who: r.get(2)?,
                    tool: r.get(3)?,
                    args: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
                    st: r.get(5)?,
                    res: r.get::<_, Option<String>>(6)?.and_then(|s| serde_json::from_str(&s).ok()),
                    ms: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    // ---- Browser extension: check before downloading whether it's already been downloaded ----
    /// Find an item by its download link; with `page` true, videos whose source page equals this link also count.
    /// The original download takes priority over converted/trimmed results, and ones whose file is gone are skipped.
    /// Live recordings don't count (`live`): each recording of a live channel's link is different content, so it can't say “already downloaded”.
    /// Saved web pages and cloned whole sites (`page`, `site`) don't count either: their source is the web page address, and counting them would make the extension say “already downloaded” about videos on that page.
    /// The callers (the extension's duplicate check, downloading subtitles by URL, sending to the AI) all want downloaded media
    pub fn find_by_url(&self, url: &str, page: bool) -> Result<Option<Asset>> {
        let url = url.split('#').next().unwrap_or(url).trim();
        if url.is_empty() {
            return Ok(None);
        }
        let db = self.db.lock().unwrap();
        let mut st = db.prepare_cached(
            "SELECT * FROM assets WHERE (source_url = ?1 OR (?2 AND page_url = ?1 AND kind = 'video')) AND live = 0 AND kind NOT IN ('page', 'site')
             ORDER BY parent_id IS NOT NULL, created_at DESC LIMIT 20",
        )?;
        let rows = st.query_map(params![url, page], |r| Self::row(&db, r))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().find(|a| a.exists))
    }
}

/// Category reads and writes, done on the same connection. Ones obtained through `Library::write` run in one transaction
pub struct Tx<'a> {
    db: &'a Connection,
}

impl Tx<'_> {
    pub fn categories(&self) -> Result<(Vec<Category>, u64)> {
        let mut st = self.db.prepare_cached(
            "SELECT c.id, c.name, c.description, c.sort, c.by, (SELECT count(*) FROM assets a WHERE a.category_id = c.id) FROM categories c ORDER BY c.sort, c.id",
        )?;
        let v = st
            .query_map([], |r| Ok(Category { id: r.get(0)?, name: r.get(1)?, desc: r.get(2)?, sort: r.get(3)?, by: r.get(4)?, count: r.get::<_, i64>(5)? as u64 }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let none: i64 = self.db.query_row("SELECT count(*) FROM assets WHERE category_id IS NULL", [], |r| r.get(0))?;
        Ok((v, none as u64))
    }

    pub fn category_exists(&self, id: i64) -> Result<bool> {
        Ok(self.db.prepare_cached("SELECT 1 FROM categories WHERE id = ?1")?.exists([id])?)
    }

    /// Categories that hold items the user placed by hand
    pub fn user_held(&self) -> Result<HashSet<i64>> {
        let mut st = self.db.prepare_cached("SELECT DISTINCT category_id FROM assets WHERE category_by = 'user' AND category_id IS NOT NULL")?;
        let v = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<i64>>>()?;
        Ok(v)
    }

    pub fn add_category(&self, name: &str, desc: &str, by: &str) -> Result<i64> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), crate::tr!("A category name can't be empty"));
        if let Some(id) = self.db.query_row("SELECT id FROM categories WHERE lower(name) = lower(?1)", [name], |r| r.get::<_, i64>(0)).optional()? {
            return Ok(id);
        }
        let sort: i64 = self.db.query_row("SELECT COALESCE(max(sort), 0) + 1 FROM categories", [], |r| r.get(0))?;
        self.db.execute(
            "INSERT INTO categories(name, description, sort, by, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![name, desc.trim(), sort, by, crate::util::now_ms()],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn update_category(&self, id: i64, name: Option<&str>, desc: Option<&str>, by: Option<&str>) -> Result<()> {
        if let Some(n) = name.map(str::trim) {
            anyhow::ensure!(!n.is_empty(), crate::tr!("A category name can't be empty"));
            let clash: Option<i64> = self.db.query_row("SELECT id FROM categories WHERE lower(name) = lower(?1) AND id != ?2", params![n, id], |r| r.get(0)).optional()?;
            anyhow::ensure!(clash.is_none(), crate::tr!("There's already a category called “{name}”", name = n));
            self.db.execute("UPDATE categories SET name = ?2 WHERE id = ?1", params![id, n])?;
        }
        if let Some(d) = desc {
            self.db.execute("UPDATE categories SET description = ?2 WHERE id = ?1", params![id, d.trim()])?;
        }
        if let Some(b) = by {
            self.db.execute("UPDATE categories SET by = ?2 WHERE id = ?1", params![id, b])?;
        }
        if name.is_some() {
            self.reindex_category(id)?;
        }
        Ok(())
    }

    fn reindex_category(&self, id: i64) -> Result<()> {
        let ids: Vec<i64> = self.db.prepare("SELECT id FROM assets WHERE category_id = ?1")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for a in ids {
            Library::reindex(self.db, a)?;
        }
        Ok(())
    }

    pub fn delete_category(&self, id: i64) -> Result<()> {
        let ids: Vec<i64> = self.db.prepare("SELECT id FROM assets WHERE category_id = ?1")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        self.db.execute("UPDATE assets SET category_id = NULL WHERE category_id = ?1", [id])?;
        self.db.execute("DELETE FROM categories WHERE id = ?1", [id])?;
        for a in ids {
            Library::reindex(self.db, a)?;
        }
        Ok(())
    }

    pub fn merge_category(&self, from: i64, into: i64) -> Result<()> {
        anyhow::ensure!(from != into, "same category");
        // The one being merged into was already deleted: don't move anything, or items would hang off a category that doesn't exist (invisible in both the category and uncategorized)
        anyhow::ensure!(self.category_exists(into)?, crate::tr!("This category no longer exists"));
        self.db.execute("UPDATE assets SET category_id = ?2 WHERE category_id = ?1", params![from, into])?;
        self.db.execute("DELETE FROM categories WHERE id = ?1", [from])?;
        self.reindex_category(into)
    }

    pub fn reorder_categories(&self, ids: &[i64]) -> Result<()> {
        for (i, id) in ids.iter().enumerate() {
            self.db.execute("UPDATE categories SET sort = ?2 WHERE id = ?1", params![id, i as i64 + 1])?;
        }
        Ok(())
    }

    pub fn set_category(&self, ids: &[i64], cat: Option<i64>, by: &str) -> Result<()> {
        if let Some(c) = cat {
            anyhow::ensure!(self.category_exists(c)?, crate::tr!("This category no longer exists"));
        }
        for id in ids {
            self.db.execute("UPDATE assets SET category_id = ?2, category_by = ?3 WHERE id = ?1", params![id, cat, by])?;
            Library::reindex(self.db, *id)?;
        }
        Ok(())
    }

    fn replace_ai_tags(&self, id: i64, tags: &[String]) -> Result<()> {
        self.db.execute("DELETE FROM tags WHERE asset_id = ?1 AND by = 'ai'", [id])?;
        for t in tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            self.db.execute("INSERT OR IGNORE INTO tags(asset_id, tag, by) VALUES (?1, ?2, 'ai')", params![id, t])?;
        }
        Ok(())
    }

    pub fn set_ai_tags(&self, id: i64, tags: &[String]) -> Result<()> {
        self.replace_ai_tags(id, tags)?;
        Library::reindex(self.db, id)
    }

    /// Write the AI categorization result: change the category and AI tags together. Returns whether it was written.
    /// If the item was deleted, the user placed it by hand while waiting for the reply (user), or the target category is gone, nothing is written (left to be filed next time)
    pub fn file_ai(&self, id: i64, cat: Option<i64>, tags: &[String]) -> Result<bool> {
        let by: Option<String> = self.db.query_row("SELECT category_by FROM assets WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        if by.as_deref().is_none_or(|b| b == "user") {
            return Ok(false);
        }
        if let Some(c) = cat {
            if !self.category_exists(c)? {
                return Ok(false);
            }
        }
        self.db.execute("UPDATE assets SET category_id = ?2, category_by = 'ai' WHERE id = ?1", params![id, cat])?;
        self.replace_ai_tags(id, tags)?;
        Library::reindex(self.db, id)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lib() -> Library {
        let l = Library::memory().unwrap();
        let a = |title: &str, kind: &str, site: &str, path: &str, tags: &[&str]| NewAsset {
            kind: kind.into(),
            title: title.into(),
            description: format!("{title} description"),
            site: site.into(),
            path: path.into(),
            format: "MP4".into(),
            size: 612_000_000,
            duration: Some(888.0),
            width: Some(1920),
            height: Some(818),
            tags: tags.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        l.add(&a("Sintel · Open Movie", "video", "YouTube", "/m/Sintel.mp4", &["Short film", "Fantasy"])).unwrap();
        l.add(&a("Tears of Steel", "video", "blender.org", "/m/tos.mp4", &["Sci-fi"])).unwrap();
        l.add(&a("Sintel soundtrack", "audio", "YouTube", "/m/Sintel.mp3", &["Soundtrack"])).unwrap();
        l
    }
    #[test]
    fn filters() {
        let l = lib();
        assert_eq!(l.query(&Query::default()).unwrap().1, 3);
        assert_eq!(l.query(&Query { kind: Some("audio".into()), ..Default::default() }).unwrap().1, 1);
        assert_eq!(l.query(&Query { site: Some("youtube".into()), ..Default::default() }).unwrap().1, 2);
        assert_eq!(l.query(&Query { tags: vec!["Sci-fi".into()], ..Default::default() }).unwrap().0[0].title, "Tears of Steel");
        assert_eq!(l.query(&Query { q: Some("sintel".into()), ..Default::default() }).unwrap().1, 2);
        // Two-letter words go through LIKE, and tag search works too
        assert_eq!(l.query(&Query { q: Some("Fantasy".into()), ..Default::default() }).unwrap().1, 1);
    }
    /// M4: kind="recording" filters to assets linked from screen_recordings, and each
    /// Asset carries `is_recording` (serialized `isRecording`) for the UI badge.
    #[test]
    fn recording_kind_and_flag() {
        let l = lib();
        let (v, _) = l.query(&Query::default()).unwrap();
        let rec_asset = v.iter().find(|a| a.title == "Sintel · Open Movie").unwrap().id;
        let other = v.iter().find(|a| a.title == "Tears of Steel").unwrap().id;
        crate::recorder::remember_recording(
            &l,
            &crate::recorder::ScreenRecording {
                id: 0,
                path: std::path::PathBuf::from("/m/Sintel.mp4"),
                asset_id: Some(rec_asset),
                title: "Sintel · Open Movie".into(),
                started_at: 1,
                duration_ms: 1000,
                bytes: 1,
                has_subtitles: false,
                has_camera: false,
                thumbnail: None,
                project_id: None,
            },
        )
        .unwrap();
        let (recs, total) = l.query(&Query { kind: Some("recording".into()), ..Default::default() }).unwrap();
        assert_eq!(total, 1);
        assert_eq!(recs[0].id, rec_asset);
        assert!(recs[0].is_recording);
        // Path-fallback link (asset_id NULL in the row) still counts
        crate::recorder::remember_recording(
            &l,
            &crate::recorder::ScreenRecording {
                id: 0,
                path: std::path::PathBuf::from("/m/tos.mp4"),
                asset_id: None,
                title: "Tears of Steel".into(),
                started_at: 2,
                duration_ms: 1000,
                bytes: 1,
                has_subtitles: false,
                has_camera: false,
                thumbnail: None,
                project_id: None,
            },
        )
        .unwrap();
        assert_eq!(l.query(&Query { kind: Some("recording".into()), ..Default::default() }).unwrap().1, 2);
        let got = l.get(other).unwrap().unwrap();
        assert!(got.is_recording, "path-linked recording flagged");
        // A plain video stays unflagged
        let audio = l.query(&Query { kind: Some("audio".into()), ..Default::default() }).unwrap().0;
        assert!(!audio[0].is_recording);
    }
    #[test]
    fn tags_and_fts() {
        let l = lib();
        let (v, _) = l.query(&Query { q: Some("Tears".into()), ..Default::default() }).unwrap();
        let id = v[0].id;
        l.add_tags(id, &["Reference clip".into()]).unwrap();
        assert_eq!(l.query(&Query { q: Some("Reference clip".into()), ..Default::default() }).unwrap().1, 1);
        l.set_transcript(id, "we need to rebuild the robot arm").unwrap();
        assert_eq!(l.query(&Query { q: Some("robot arm".into()), ..Default::default() }).unwrap().0[0].id, id);
        l.remove_tag(id, "Reference clip").unwrap();
        assert_eq!(l.query(&Query { q: Some("Reference clip".into()), ..Default::default() }).unwrap().1, 0);
        let a = l.get(id).unwrap().unwrap();
        assert_eq!((a.res.as_str(), a.dur.as_str(), a.size.as_str()), ("1920×818", "14:48", "612 MB"));
    }
    #[test]
    fn tag_counts_and_paging() {
        let l = lib();
        let t = l.tags().unwrap();
        assert_eq!(t.len(), 4);
        assert!(t.iter().all(|(_, n)| *n == 1));
        let id = l.by_path(Path::new("/m/tos.mp4")).unwrap().unwrap().id;
        l.add_tags(id, &["Short film".into()]).unwrap();
        assert_eq!(l.tags().unwrap()[0], ("Short film".to_string(), 2));
        // Paging: the total isn't affected by limit / offset, and two pages together make up everything
        let q = |offset| Query { limit: Some(2), offset: Some(offset), ..Default::default() };
        let (a, total) = l.query(&q(0)).unwrap();
        let (b, total2) = l.query(&q(2)).unwrap();
        assert_eq!((a.len(), b.len(), total, total2), (2, 1, 3, 3));
        assert!(a.iter().all(|x| x.id != b[0].id));
        // Keywords + tags + paging together
        let (v, n) = l.query(&Query { q: Some("sintel".into()), tags: vec!["Short film".into()], limit: Some(1), ..Default::default() }).unwrap();
        assert_eq!((v.len(), n), (1, 1));
    }
    #[test]
    fn cache_and_remove() {
        let l = lib();
        let id = l.by_path(Path::new("/m/tos.mp4")).unwrap().unwrap().id;
        assert!(l.cache_get(id, "subs").unwrap().is_none());
        l.cache_set(id, "subs", "[1]").unwrap();
        l.cache_set(id, "subs", "[2]").unwrap();
        assert_eq!(l.cache_get(id, "subs").unwrap().unwrap().0, "[2]");
        l.remove(id).unwrap();
        assert!(l.get(id).unwrap().is_none());
        assert!(l.cache_get(id, "subs").unwrap().is_none());
        assert_eq!(l.query(&Query { q: Some("Tears".into()), ..Default::default() }).unwrap().1, 0);
        assert_eq!(l.tags().unwrap().iter().find(|(t, _)| t == "Sci-fi"), None);
    }
    #[test]
    fn readd_keeps_id() {
        let l = lib();
        let id = l.by_path(Path::new("/m/tos.mp4")).unwrap().unwrap().id;
        let id2 = l.add(&NewAsset { kind: "video".into(), title: "ToS again".into(), path: "/m/tos.mp4".into(), ..Default::default() }).unwrap();
        assert_eq!(id, id2);
        assert_eq!(l.get(id).unwrap().unwrap().tags, vec!["Sci-fi"]);
    }

    /// Wrap-up round item 2: live recordings don't count as “already downloaded” (each recording of a live channel's link is different content), ordinary videos behave as before
    #[test]
    fn live_recordings_are_not_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        let f = |n: &str| {
            let p = dir.path().join(n);
            std::fs::write(&p, b"x").unwrap();
            p
        };
        let l = Library::memory().unwrap();
        // The same live channel recorded once (the whole page handed to yt-dlp: source link and source page are both the channel address)
        let ch = "https://live.example.com/channel/1";
        let rec = l.add(&NewAsset { kind: "video".into(), title: "Live 2026-11-24 08_00".into(), source_url: ch.into(), page_url: ch.into(), path: f("rec.mp4"), live: true, ..Default::default() }).unwrap();
        assert!(l.get(rec).unwrap().unwrap().live);
        assert!(l.find_by_url(ch, false).unwrap().is_none() && l.find_by_url(ch, true).unwrap().is_none(), "a recorded live link doesn't count as downloaded");
        // A convert of a live recording (carrying the same source link) doesn't count either
        l.add(&NewAsset { kind: "audio".into(), title: "Live mp3".into(), source_url: ch.into(), path: f("rec.mp3"), parent_id: Some(rec), live: true, ..Default::default() }).unwrap();
        assert!(l.find_by_url(ch, true).unwrap().is_none());
        // A local live HLS recording: the extension looks it up by the M3U8 address
        let m3u8 = "http://127.0.0.1:18791/hls/live.m3u8";
        l.add(&NewAsset { kind: "video".into(), title: "live".into(), source_url: m3u8.into(), page_url: "http://127.0.0.1:18791/live.html".into(), path: f("live.mp4"), live: true, ..Default::default() }).unwrap();
        assert!(l.find_by_url(m3u8, false).unwrap().is_none() && l.find_by_url("http://127.0.0.1:18791/live.html", true).unwrap().is_none());
        // Ordinary videos behave as before
        let vod = "https://video.example.com/watch/7";
        let id = l.add(&NewAsset { kind: "video".into(), title: "VOD".into(), source_url: vod.into(), page_url: vod.into(), path: f("vod.mp4"), ..Default::default() }).unwrap();
        assert_eq!(l.find_by_url(vod, true).unwrap().map(|a| a.id), Some(id));
        assert!(!l.get(id).unwrap().unwrap().live);
        // The same link was both recorded live and downloaded as an ordinary video (the replay after the stream ended): it counts as a downloaded replay
        let vod2 = l.add(&NewAsset { kind: "video".into(), title: "Replay".into(), source_url: ch.into(), page_url: ch.into(), path: f("replay.mp4"), ..Default::default() }).unwrap();
        assert_eq!(l.find_by_url(ch, true).unwrap().map(|a| a.id), Some(vod2));
        // Re-adding the same file updates this too (a recording re-added as an ordinary download is no longer live)
        l.add(&NewAsset { kind: "video".into(), title: "live".into(), source_url: m3u8.into(), path: dir.path().join("live.mp4"), ..Default::default() }).unwrap();
        assert!(l.find_by_url(m3u8, false).unwrap().is_some());
    }

    /// Categories: create, rename, merge, delete; place items and query by category; hand-placed items are remembered; category names and AI descriptions are searchable
    #[test]
    fn categories_basic() {
        let l = lib();
        let all = l.query(&Query::default()).unwrap().0;
        let (a, b, c) = (all[0].id, all[1].id, all[2].id);
        let film = l.add_category("Film & TV", "Movies and short films", "ai").unwrap();
        let music = l.add_category("Music", "", "ai").unwrap();
        assert_eq!(l.add_category(" Film & TV ", "", "user").unwrap(), film, "same name reuses the existing one");
        l.set_category(&[a, b], Some(film), "ai").unwrap();
        l.set_category(&[c], Some(music), "user").unwrap();
        let (cats, none) = l.categories().unwrap();
        assert_eq!((cats.len(), cats[0].count, cats[1].count, none), (2, 2, 1, 0));
        assert_eq!(l.query(&Query { cat: Some(film), ..Default::default() }).unwrap().1, 2);
        assert_eq!(l.query(&Query { category: Some("Music".into()), ..Default::default() }).unwrap().1, 1);
        assert_eq!(l.get(c).unwrap().unwrap().category_by, "user");
        // Category names go into full-text search; renaming follows along
        assert_eq!(l.query(&Query { q: Some("Film & TV".into()), ..Default::default() }).unwrap().1, 2);
        l.update_category(film, Some("Movies"), None, Some("user")).unwrap();
        assert_eq!(l.query(&Query { q: Some("Movies".into()), ..Default::default() }).unwrap().1, 2);
        assert!(l.update_category(film, Some("Music"), None, None).is_err(), "can't share a name with another category");
        // Items placed by hand aren't in “to organize”
        assert_eq!(l.pick(&Pick::NotByUser).unwrap().len(), 2);
        // Merge: items move over
        l.merge_category(music, film).unwrap();
        let (cats, _) = l.categories().unwrap();
        assert_eq!((cats.len(), cats[0].count), (1, 3));
        // Delete a category: items go back to uncategorized, and who placed them is still recorded
        l.delete_category(film).unwrap();
        let (cats, none) = l.categories().unwrap();
        assert_eq!((cats.len(), none), (0, 3));
        assert_eq!(l.query(&Query { cat: Some(0), ..Default::default() }).unwrap().1, 3);
        assert_eq!(l.get(c).unwrap().unwrap().category_by, "user");
        assert_eq!(l.pick(&Pick::Uncategorized).unwrap().len(), 2);
        // The cover description the AI wrote is searchable too
        l.cache_set_indexed(a, "ai_caption", "A screen demo of a scheduling app").unwrap();
        assert_eq!(l.query(&Query { q: Some("scheduling".into()), ..Default::default() }).unwrap().0[0].id, a);
    }

    /// Category ids are never reused; placing into or merging into a category that's gone errors without leaving dangling items;
    /// the AI categorization result doesn't overwrite hand-placed items; anything failing midway in `write` is rolled back
    #[test]
    fn categories_stay_consistent() {
        let l = lib();
        let all = l.query(&Query::default()).unwrap().0;
        let (a, b) = (all[0].id, all[1].id);
        let x = l.add_category("Alpha", "", "ai").unwrap();
        let y = l.add_category("Beta", "", "ai").unwrap();
        l.delete_category(y).unwrap();
        let z = l.add_category("Gamma", "", "ai").unwrap();
        assert!(z > y, "after deleting the highest-id category, a new one doesn't reuse its id");
        assert!(l.set_category(&[a], Some(y), "user").is_err());
        assert!(l.merge_category(x, y).is_err());
        assert_eq!(l.get(a).unwrap().unwrap().category_id, None);
        assert_eq!(l.categories().unwrap().0.iter().find(|c| c.id == x).unwrap().count, 0);
        // file_ai: hand-placed items and missing categories are left alone, the rest get the category and AI tags
        l.set_category(&[b], Some(z), "user").unwrap();
        let tags = vec!["Tag".to_string()];
        assert!(!l.write(|t| t.file_ai(b, Some(x), &tags)).unwrap());
        assert!(!l.write(|t| t.file_ai(a, Some(y), &tags)).unwrap());
        assert!(l.write(|t| t.file_ai(a, Some(x), &tags)).unwrap());
        let got = l.get(a).unwrap().unwrap();
        assert_eq!((got.category_id, got.category_by.as_str(), got.ai_tags), (Some(x), "ai", tags));
        assert_eq!(l.get(b).unwrap().unwrap().category_id, Some(z));
        // Fail midway: what was done before is rolled back too
        let r: Result<()> = l.write(|t| {
            t.add_category("Delta", "", "ai")?;
            t.delete_category(x)?;
            anyhow::bail!("failed midway")
        });
        assert!(r.is_err());
        let names: Vec<String> = l.categories().unwrap().0.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Alpha", "Gamma"]);
        assert_eq!(l.get(a).unwrap().unwrap().category_id, Some(x));
    }

    /// AI tags are kept separately: replacing and clearing only touch the AI's; a user tag with the same name becomes the user's
    #[test]
    fn ai_tags_are_separate() {
        let l = lib();
        let id = l.by_path(Path::new("/m/tos.mp4")).unwrap().unwrap().id;
        l.set_ai_tags(id, &["Robot".into(), "Sci-fi".into(), "Amsterdam".into()]).unwrap();
        let a = l.get(id).unwrap().unwrap();
        assert_eq!(a.tags, vec!["Sci-fi", "Robot", "Amsterdam"], "names the user already has aren't added again");
        assert_eq!(a.ai_tags, vec!["Robot", "Amsterdam"]);
        l.add_tags(id, &["Robot".into()]).unwrap();
        assert_eq!(l.get(id).unwrap().unwrap().ai_tags, vec!["Amsterdam"]);
        assert_eq!(l.query(&Query { q: Some("Amsterdam".into()), ..Default::default() }).unwrap().1, 1);
        assert_eq!(l.clear_ai_tags().unwrap(), 1);
        assert_eq!(l.get(id).unwrap().unwrap().tags, vec!["Sci-fi", "Robot"]);
    }

    /// Libraries created by September's first version have no live column: it's added on open, existing items are all non-live and still searchable;
    /// after the column is added, the old version's style (INSERT naming its columns, SELECT * reading by column name) still reads and writes fine — going back to the old version doesn't break
    #[test]
    fn old_library_gets_live_column() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("nexusvl.db");
        let file = dir.path().join("v.mp4");
        std::fs::write(&file, b"x").unwrap();
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(SCHEMA).unwrap();
            assert!(!c.prepare("SELECT 1 FROM pragma_table_info('assets') WHERE name = 'live'").unwrap().exists([]).unwrap(), "the first-version table has no live column");
            c.execute(
                "INSERT INTO assets(kind,title,description,source_url,page_url,site,uploader,path,format,width,height,duration,size,thumb,parent_id,created_at)
                 VALUES ('video','old','','https://a.com/v.mp4','https://a.com/watch/1','a.com','',?1,'MP4',640,360,10.0,1,NULL,NULL,1)",
                [file.display().to_string()],
            )
            .unwrap();
            c.execute("INSERT INTO tags(asset_id, tag) VALUES (1, 'Old tag')", []).unwrap();
        }
        let l = Library::open(&db).unwrap();
        let a = l.find_by_url("https://a.com/watch/1", true).unwrap().unwrap();
        assert_eq!((a.title.as_str(), a.live, a.tags.clone()), ("old", false, vec!["Old tag".to_string()]));
        // The category columns were added too: old items are “not organized yet”, old tags count as the user's
        assert_eq!((a.category_id, a.category_by.as_str(), a.ai_tags.len()), (None, "", 0));
        l.add(&NewAsset { kind: "video".into(), title: "Newly recorded".into(), source_url: "https://a.com/live".into(), path: dir.path().join("r.mp4"), live: true, ..Default::default() }).unwrap();
        drop(l);
        // Open it again: the columns are already there and aren't added again
        let l = Library::open(&db).unwrap();
        assert_eq!(l.count().unwrap(), 2);
        drop(l);
        // The old version's style still works
        let c = Connection::open(&db).unwrap();
        c.execute(
            "INSERT INTO assets(kind,title,description,source_url,page_url,site,uploader,path,format,width,height,duration,size,thumb,parent_id,created_at)
             VALUES ('audio','old version downloaded another','','https://b.com/a.mp3','','b.com','','/m/a.mp3','MP3',NULL,NULL,3.0,1,NULL,NULL,2)",
            [],
        )
        .unwrap();
        let titles: Vec<String> = c.prepare("SELECT * FROM assets ORDER BY id").unwrap().query_map([], |r| r.get("title")).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(titles, ["old", "Newly recorded", "old version downloaded another"]);
        let live: i64 = c.query_row("SELECT live FROM assets WHERE title = 'old version downloaded another'", [], |r| r.get(0)).unwrap();
        assert_eq!(live, 0, "what the old version writes defaults to not live");
    }
}
