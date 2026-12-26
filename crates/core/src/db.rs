//! The SQLite index: papers, tags, collections, links and a full-text index over all of them.
//! One connection per thread; WAL mode so the app and the CLI can share the file.

use crate::model::{Collection, Feed, FeedItem, Highlight, Link, LinkView, Paper, ReadState, Reference, Status, Summary, SummaryVersion, TagCount};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct Db {
    conn: Connection,
}

/// Small, independently editable fields. Reading these doesn't decode the digest.
pub struct Personal {
    pub id: i64,
    pub starred: bool,
    pub read_state: ReadState,
    pub notes: String,
    pub updated_at: i64,
}

/// A record's latest entry in the change log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedChange {
    pub seq: i64,
    /// `paper`, `collection` or `feed`.
    pub kind: String,
    /// The paper's key, the collection's name, the feed's words.
    pub ident: String,
    pub deleted: bool,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS papers (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    doi TEXT,
    title TEXT NOT NULL DEFAULT '',
    authors TEXT NOT NULL DEFAULT '[]',
    year INTEGER,
    venue TEXT,
    abstract TEXT,
    url TEXT,
    pdf TEXT,
    source TEXT,
    status TEXT NOT NULL,
    status_detail TEXT,
    summary TEXT,
    user_notes TEXT NOT NULL DEFAULT '',
    starred INTEGER NOT NULL DEFAULT 0,
    added_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS papers_doi ON papers(doi) WHERE doi IS NOT NULL;
CREATE TABLE IF NOT EXISTS tags (
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    auto INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (paper_id, tag)
);
CREATE INDEX IF NOT EXISTS tags_tag ON tags(tag);
CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS paper_collections (
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    PRIMARY KEY (paper_id, collection_id)
);
CREATE TABLE IF NOT EXISTS links (
    src INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    dst INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    relation TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (src, dst, relation)
);
CREATE INDEX IF NOT EXISTS links_by_destination ON links(dst);
CREATE TABLE IF NOT EXISTS refs (
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    idx INTEGER NOT NULL,
    doi TEXT,
    text TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (paper_id, idx)
);
CREATE INDEX IF NOT EXISTS refs_doi ON refs(doi);
CREATE TABLE IF NOT EXISTS highlights (
    id INTEGER PRIMARY KEY,
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    page INTEGER NOT NULL,
    quote TEXT NOT NULL,
    comment TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS summary_history (
    id INTEGER PRIMARY KEY,
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    summary TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS feeds (
    id INTEGER PRIMARY KEY,
    query TEXT NOT NULL UNIQUE,
    sources TEXT NOT NULL DEFAULT 'arxiv,preprints',
    created_at INTEGER NOT NULL,
    checked_at INTEGER
);
CREATE TABLE IF NOT EXISTS feed_items (
    id INTEGER PRIMARY KEY,
    feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    ident TEXT NOT NULL,
    title TEXT NOT NULL,
    authors TEXT NOT NULL DEFAULT '',
    date TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT '',
    abstract TEXT NOT NULL DEFAULT '',
    url TEXT NOT NULL DEFAULT '',
    seen INTEGER NOT NULL DEFAULT 0,
    dismissed INTEGER NOT NULL DEFAULT 0,
    found_at INTEGER NOT NULL,
    UNIQUE (feed_id, ident)
);
CREATE TABLE IF NOT EXISTS watch_seen (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    op TEXT NOT NULL,
    at INTEGER NOT NULL,
    uid TEXT NOT NULL DEFAULT ''
);
-- On a home base: the edits its devices sent, by their id, with what came of each. One sent again,
-- because the answer was lost on the way, is not made twice.
CREATE TABLE IF NOT EXISTS edits_made (
    uid TEXT PRIMARY KEY,
    result TEXT NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
-- The keys a paper had before (a new one gets its real key once it is known), so a device that
-- still uses an old key is understood.
CREATE TABLE IF NOT EXISTS former_keys (
    key TEXT PRIMARY KEY,
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE
);
CREATE TRIGGER IF NOT EXISTS keep_former_key AFTER UPDATE OF key ON papers WHEN OLD.key IS NOT NEW.key BEGIN
    INSERT OR REPLACE INTO former_keys (key, paper_id) VALUES (OLD.key, NEW.id);
END;
-- A removed paper's id is not given to the next one: a reading still under way, or a removal that
-- waits for its undo, may hold on to it.
CREATE TRIGGER IF NOT EXISTS keep_last_id AFTER DELETE ON papers BEGIN
    INSERT INTO sync_meta (key, value) VALUES ('last_paper_id', OLD.id)
        ON CONFLICT (key) DO UPDATE SET value = MAX(CAST(value AS INTEGER), OLD.id);
END;
-- On a device: the files its home base has for each paper, of which it may keep only some.
CREATE TABLE IF NOT EXISTS home_files (
    paper_id INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    hash TEXT NOT NULL,
    size INTEGER NOT NULL,
    PRIMARY KEY (paper_id, path)
);
CREATE VIRTUAL TABLE IF NOT EXISTS papers_fts USING fts5(title, authors, body, tags, tokenize = 'porter unicode61');
-- The papers' own text: only the index of it, since text/<key>.md holds the words. `stamp` tells
-- which version of the file was indexed (see `Library::index_texts`).
CREATE VIRTUAL TABLE IF NOT EXISTS texts_fts USING fts5(body, content = '', contentless_delete = 1, tokenize = 'porter unicode61');
CREATE TABLE IF NOT EXISTS texts_indexed (paper_id INTEGER PRIMARY KEY, stamp TEXT NOT NULL);
"#;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The time now, here, as SQLite's `strftime` writes it.
pub fn local_time(format: &str) -> Result<String> {
    Ok(Connection::open_in_memory()?.query_row("SELECT strftime(?1, 'now', 'localtime')", [format], |r| r.get(0))?)
}

/// Check a copy made by [`Db::copy_to`], without changing it. Returns its papers' keys and PDFs.
pub fn check_copy(path: &Path) -> Result<Vec<(String, Option<String>)>> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let found: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    ensure!(found == "ok", "it is damaged: {found}");
    let mut st = conn.prepare("SELECT key, pdf FROM papers")?;
    let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

/// Columns added after the first release: (name, declaration).
const ADDED_COLUMNS: &[(&str, &str)] = &[("read_state", "TEXT NOT NULL DEFAULT 'to-read'"), ("pdf_hash", "TEXT"), ("refs_at", "INTEGER")];

/// The change log: every write to a record that syncs adds a row, in order. A record is a
/// paper (by key, with all that hangs off it: tags, collections, highlights, links, readings),
/// a collection (by name) or a followed topic (a feed, by its words). Triggers keep it, so
/// writes from the app, the CLI and the server are all logged.
const CHANGE_LOG: &str = r#"
CREATE TABLE IF NOT EXISTS changes (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    ident TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS changes_record ON changes(kind, ident);
CREATE TRIGGER IF NOT EXISTS log_paper_insert AFTER INSERT ON papers BEGIN
    INSERT INTO changes (kind, ident, at) VALUES ('paper', NEW.key, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_paper_update AFTER UPDATE ON papers BEGIN
    INSERT INTO changes (kind, ident, deleted, at) SELECT 'paper', OLD.key, 1, strftime('%s', 'now') WHERE OLD.key IS NOT NEW.key;
    INSERT INTO changes (kind, ident, at) VALUES ('paper', NEW.key, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_paper_delete AFTER DELETE ON papers BEGIN
    INSERT INTO changes (kind, ident, deleted, at) VALUES ('paper', OLD.key, 1, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_collection_insert AFTER INSERT ON collections BEGIN
    INSERT INTO changes (kind, ident, at) VALUES ('collection', NEW.name, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_collection_update AFTER UPDATE ON collections BEGIN
    INSERT INTO changes (kind, ident, deleted, at) SELECT 'collection', OLD.name, 1, strftime('%s', 'now') WHERE OLD.name IS NOT NEW.name;
    INSERT INTO changes (kind, ident, at) VALUES ('collection', NEW.name, strftime('%s', 'now'));
    INSERT INTO changes (kind, ident, at) SELECT 'paper', p.key, strftime('%s', 'now') FROM paper_collections pc JOIN papers p ON p.id = pc.paper_id WHERE pc.collection_id = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS log_collection_delete AFTER DELETE ON collections BEGIN
    INSERT INTO changes (kind, ident, deleted, at) VALUES ('collection', OLD.name, 1, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_feed_insert AFTER INSERT ON feeds BEGIN
    INSERT INTO changes (kind, ident, at) VALUES ('feed', NEW.query, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_feed_update AFTER UPDATE ON feeds BEGIN
    INSERT INTO changes (kind, ident, deleted, at) SELECT 'feed', OLD.query, 1, strftime('%s', 'now') WHERE OLD.query IS NOT NEW.query;
    INSERT INTO changes (kind, ident, at) VALUES ('feed', NEW.query, strftime('%s', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS log_feed_delete AFTER DELETE ON feeds BEGIN
    INSERT INTO changes (kind, ident, deleted, at) VALUES ('feed', OLD.query, 1, strftime('%s', 'now'));
END;
"#;

/// Rows that belong to a paper or a feed: `(table, the column naming its owner, the owner's
/// kind, the owner's table, the owner's identifying column)`. A write to one is a change to
/// its owner.
const LOGGED_CHILDREN: &[(&str, &str, &str, &str, &str)] = &[
    ("tags", "paper_id", "paper", "papers", "key"),
    ("paper_collections", "paper_id", "paper", "papers", "key"),
    ("refs", "paper_id", "paper", "papers", "key"),
    ("highlights", "paper_id", "paper", "papers", "key"),
    ("summary_history", "paper_id", "paper", "papers", "key"),
    ("links", "src", "paper", "papers", "key"),
    ("links", "dst", "paper", "papers", "key"),
    ("feed_items", "feed_id", "feed", "feeds", "query"),
];

/// The triggers for [`LOGGED_CHILDREN`]. A row whose owner is gone (a paper's own delete,
/// cascading) logs nothing: the owner's delete is logged already.
fn child_triggers() -> String {
    let mut sql = String::new();
    for (table, col, kind, owners, ident) in LOGGED_CHILDREN {
        let log = |row: &str| format!("INSERT INTO changes (kind, ident, at) SELECT '{kind}', {ident}, strftime('%s', 'now') FROM {owners} WHERE id = {row}.{col};");
        for (op, rows) in [("INSERT", &["NEW"][..]), ("UPDATE", &["OLD", "NEW"][..]), ("DELETE", &["OLD"][..])] {
            let body = rows.iter().map(|r| log(r)).collect::<Vec<_>>().join("\n    ");
            sql.push_str(&format!("CREATE TRIGGER IF NOT EXISTS log_{table}_{col}_{} AFTER {op} ON {table} BEGIN\n    {body}\nEND;\n", op.to_lowercase()));
        }
    }
    sql
}

/// The format of the index, kept in its `user_version`. Raise it with a change that an older
/// Papyrus would get wrong or lose, and not for a table or column it can ignore: a library of a
/// higher format is not opened. Libraries from before formats were counted say 0.
const FORMAT: i64 = 1;

fn format_of(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

fn check_format(conn: &Connection) -> Result<()> {
    let found = format_of(conn)?;
    ensure!(found <= FORMAT, "This library was made by a newer Papyrus (format {found}; this one knows up to {FORMAT}). Update Papyrus to open it");
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    let new_log = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'changes'", [], |r| r.get::<_, i64>(0))? == 0;
    conn.execute_batch(CHANGE_LOG)?;
    conn.execute_batch(&child_triggers())?;
    if new_log {
        // A library from before the log: every record counts as changed once, so a device that
        // syncs from the start gets all of it.
        conn.execute_batch(
            "INSERT INTO changes (kind, ident, at) SELECT 'paper', key, strftime('%s', 'now') FROM papers ORDER BY id;
             INSERT INTO changes (kind, ident, at) SELECT 'collection', name, strftime('%s', 'now') FROM collections ORDER BY id;
             INSERT INTO changes (kind, ident, at) SELECT 'feed', query, strftime('%s', 'now') FROM feeds ORDER BY id;",
        )?;
    }
    let have: Vec<String> = {
        let mut st = conn.prepare("PRAGMA table_info(papers)")?;
        st.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<_>>()?
    };
    for (name, decl) in ADDED_COLUMNS {
        if !have.iter().any(|h| h == name) {
            conn.execute_batch(&format!("ALTER TABLE papers ADD COLUMN {name} {decl}"))?;
        }
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS papers_hash ON papers(pdf_hash)")?;
    // Highlights gain an id that is the same on every device.
    let has_uid = conn.prepare("SELECT 1 FROM pragma_table_info('highlights') WHERE name = 'uid'")?.exists([])?;
    if !has_uid {
        conn.execute_batch(
            "ALTER TABLE highlights ADD COLUMN uid TEXT;
             UPDATE highlights SET uid = lower(hex(randomblob(8))) WHERE uid IS NULL;",
        )?;
    }
    conn.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS highlights_uid ON highlights(uid)")?;
    // Edits waiting to be sent gain an id, by which the home base knows one it has had.
    if !conn.prepare("SELECT 1 FROM pragma_table_info('outbox') WHERE name = 'uid'")?.exists([])? {
        conn.execute_batch(
            "ALTER TABLE outbox ADD COLUMN uid TEXT NOT NULL DEFAULT '';
             UPDATE outbox SET uid = lower(hex(randomblob(8)));",
        )?;
    }
    if format_of(conn)? < FORMAT {
        conn.pragma_update(None, "user_version", FORMAT)?;
    }
    Ok(())
}

const COLS: &str = "id, key, doi, title, authors, year, venue, abstract, url, pdf, source, status, status_detail, summary, user_notes, starred, added_at, updated_at, read_state";

/// A stored summary, with LaTeX that an earlier reading over-escaped put right.
fn parse_summary(json: &str) -> Option<Summary> {
    let mut v: serde_json::Value = serde_json::from_str(json).ok()?;
    crate::agent::fix_latex_backslashes(&mut v);
    serde_json::from_value(v).ok()
}

/// Keep the encoded digest from the same SQLite row, not a second, possibly newer
/// read. Opening the detail pane trades the JSON buffer for a parsed summary once.
pub struct DeferredSummary {
    json: std::cell::Cell<Option<String>>,
    parsed: std::cell::OnceCell<Option<Box<Summary>>>,
}

impl DeferredSummary {
    pub fn get(&self) -> Option<&Summary> {
        self.parsed.get_or_init(|| parse_summary(&self.json.take()?).map(Box::new)).as_deref()
    }
}

fn paper_row(r: &Row) -> rusqlite::Result<Paper> {
    read_row(r, None)
}

fn read_row(r: &Row, deferred: Option<&mut HashMap<i64, DeferredSummary>>) -> rusqlite::Result<Paper> {
    let id = r.get(0)?;
    let authors: String = r.get(4)?;
    let json: Option<String> = r.get(13)?;
    let summary = match (json, deferred) {
        (Some(json), Some(map)) => {
            map.insert(id, DeferredSummary { json: std::cell::Cell::new(Some(json)), parsed: Default::default() });
            None
        }
        (Some(json), None) => parse_summary(&json),
        (None, _) => None,
    };
    let status: String = r.get(11)?;
    Ok(Paper {
        id,
        key: r.get(1)?,
        doi: r.get(2)?,
        title: r.get(3)?,
        authors: serde_json::from_str(&authors).unwrap_or_default(),
        year: r.get(5)?,
        venue: r.get(6)?,
        abstract_: r.get(7)?,
        url: r.get(8)?,
        pdf: r.get(9)?,
        source: r.get(10)?,
        status: Status::parse(&status),
        status_detail: r.get(12)?,
        summary,
        user_notes: r.get(14)?,
        starred: r.get::<_, i64>(15)? != 0,
        added_at: r.get(16)?,
        updated_at: r.get(17)?,
        read_state: ReadState::parse(&r.get::<_, String>(18)?),
        tags: Vec::new(),
        collections: Vec::new(),
    })
}

/// Normalise a tag: lowercase, words joined by hyphens, no punctuation but `-` and `/`.
pub fn norm_tag(t: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in t.trim().trim_start_matches('#').chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '/' || c == '+' || c == '.' {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out
}

/// A user's search box text as an FTS5 query: every word must match, as a prefix.
fn fts_words(q: &str) -> Vec<String> {
    // A hyphen alone is no word.
    q.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| w.contains(|c: char| c != '-')).map(|w| format!("\"{w}\"*")).collect()
}

/// Words that say nothing of what a question or a paper is about.
const LITTLE: &[&str] = &[
    "a", "about", "after", "again", "all", "also", "among", "an", "and", "answer", "any", "are", "as", "at", "be", "been", "before", "between", "both", "but", "by", "can", "compare", "could", "did", "do", "does",
    "each", "find", "for", "from", "had", "has", "have", "here", "how", "if", "in", "into", "is", "it", "its", "library", "many", "may", "me", "more", "most", "much", "my", "no", "not", "of", "on", "one", "or",
    "other", "our", "over", "paper", "papers", "question", "say", "show", "shows", "should", "so", "some", "study", "studies", "such", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this",
    "those", "through", "to", "under", "used", "using", "was", "we", "were", "what", "when", "where", "whether", "which", "while", "who", "why", "will", "with", "within", "would", "you", "your",
];

/// The words of a text that tell what it is about, as an FTS5 query for the papers with any of
/// them. The first ones only: a question's own, or a paper's title and abstract.
fn fts_about(text: &str) -> Option<String> {
    const MOST: usize = 64;
    let mut seen = HashSet::new();
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1)
        .map(str::to_lowercase)
        .filter(|w| !LITTLE.contains(&w.as_str()) && seen.insert(w.clone()))
        .take(MOST)
        .map(|w| format!("\"{w}\""))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

/// A paper that a search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: i64,
    /// Some of the words are only in the paper's own text, not in its record, reading or notes.
    pub in_text: bool,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        // Before anything is written to it.
        check_format(&conn)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&conn)?;
        Ok(Db { conn })
    }

    pub fn in_memory() -> Result<Db> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&conn)?;
        Ok(Db { conn })
    }

    /// Write a copy of the index as it stands now to a new file at `path`.
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        self.conn.execute("VACUUM INTO ?1", [path.to_string_lossy()])?;
        Ok(())
    }

    /// The latest change to each record changed after `since`, oldest first, at most `limit`
    /// of them. A record changed many times comes once, at its last change.
    pub fn changes_since(&self, since: i64, limit: usize) -> Result<Vec<LoggedChange>> {
        // SQLite takes the bare columns of a MAX() group from the row with the max.
        let mut st = self.conn.prepare(
            "SELECT MAX(seq), kind, ident, deleted FROM changes WHERE seq > ?1 GROUP BY kind, ident ORDER BY MAX(seq) LIMIT ?2",
        )?;
        let v = st
            .query_map(params![since, limit as i64], |r| Ok(LoggedChange { seq: r.get(0)?, kind: r.get(1)?, ident: r.get(2)?, deleted: r.get::<_, i64>(3)? != 0 }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Let the library grow by `pages` at most, as on a disk about to be full; `None`: freely.
    #[cfg(test)]
    pub(crate) fn limit_growth(&self, pages: Option<i64>) {
        let now: i64 = self.conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        let to = pages.map_or(i64::from(u32::MAX - 1), |n| now + n);
        self.conn.query_row(&format!("PRAGMA max_page_count = {to}"), [], |_| Ok(())).unwrap();
    }

    /// The number of the last change, 0 for none.
    pub fn latest_change(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes", [], |r| r.get(0))?)
    }

    /// Drop the log rows a later change to the same record supersedes: a pull only ever needs
    /// each record's last one. Returns how many went.
    pub fn compact_changes(&self) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM changes WHERE seq NOT IN (SELECT MAX(seq) FROM changes GROUP BY kind, ident)", [])?)
    }

    // Syncing with a home base.

    /// A device's edit waiting to be sent, as JSON.
    pub fn outbox_push(&self, op: &str) -> Result<()> {
        self.conn.execute("INSERT INTO outbox (op, at, uid) VALUES (?1, ?2, lower(hex(randomblob(8))))", params![op, now()])?;
        Ok(())
    }

    /// The edits waiting to be sent, oldest first: (number, JSON).
    pub fn outbox(&self) -> Result<Vec<(i64, String)>> {
        let mut st = self.conn.prepare("SELECT seq, op FROM outbox ORDER BY seq")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The ids of the edits waiting to be sent, by their number.
    pub fn outbox_ids(&self) -> Result<HashMap<i64, String>> {
        let mut st = self.conn.prepare("SELECT seq, uid FROM outbox")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// What came of the edit a device gave this id, if it was made here, as JSON.
    pub fn edit_made(&self, uid: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT result FROM edits_made WHERE uid = ?1", [uid], |r| r.get(0)).optional()?)
    }

    pub fn set_edit_made(&self, uid: &str, result: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO edits_made (uid, result, at) VALUES (?1, ?2, ?3)", params![uid, result, now()])?;
        Ok(())
    }

    /// Forget the edits made more than `age` seconds ago.
    pub fn forget_edits_made(&self, age: i64) -> Result<()> {
        self.conn.execute("DELETE FROM edits_made WHERE at < ?1", [now() - age])?;
        Ok(())
    }

    /// Put another edit in the place of one that waits, or none.
    pub fn outbox_replace(&self, seq: i64, op: Option<&str>) -> Result<()> {
        match op {
            Some(op) => self.conn.execute("UPDATE outbox SET op = ?2 WHERE seq = ?1", params![seq, op])?,
            None => self.conn.execute("DELETE FROM outbox WHERE seq = ?1", [seq])?,
        };
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM sync_meta WHERE key=?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute("INSERT INTO sync_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
        Ok(())
    }

    /// This library's id, made the first time it is asked for: a home base gives it to its
    /// devices, so a device can tell when it is pointed at a different library.
    pub fn library_id(&self) -> Result<String> {
        self.conn.execute("INSERT OR IGNORE INTO sync_meta (key, value) VALUES ('library_id', lower(hex(randomblob(12))))", [])?;
        Ok(self.meta("library_id")?.unwrap_or_default())
    }

    /// Set a paper's tags to exactly these (tag, added by the reader).
    pub fn set_tags_exactly(&self, id: i64, tags: &[(String, bool)]) -> Result<()> {
        let have = self.tags_with_origin(id)?;
        if have.len() == tags.len() && have.iter().all(|t| tags.contains(t)) {
            return Ok(());
        }
        self.conn.execute("DELETE FROM tags WHERE paper_id=?1", [id])?;
        for (tag, auto) in tags {
            self.conn.execute("INSERT OR IGNORE INTO tags (paper_id, tag, auto) VALUES (?1, ?2, ?3)", params![id, tag, *auto as i64])?;
        }
        self.reindex(id)
    }

    /// Set a paper's earlier readings to exactly these (reading, when it was made).
    pub fn set_summary_versions(&self, paper: i64, versions: &[(Summary, i64)]) -> Result<()> {
        let have: Vec<(Summary, i64)> = self.summary_versions(paper)?.into_iter().map(|v| (v.summary, v.created_at)).collect();
        if have.len() == versions.len() && have.iter().all(|v| versions.contains(v)) {
            return Ok(());
        }
        self.conn.execute("DELETE FROM summary_history WHERE paper_id=?1", [paper])?;
        for (s, at) in versions {
            self.conn.execute("INSERT INTO summary_history (paper_id, summary, created_at) VALUES (?1, ?2, ?3)", params![paper, serde_json::to_string(s)?, at])?;
        }
        Ok(())
    }

    /// Set a followed topic's sources and when it was last looked at, making it if need be.
    pub fn put_feed(&self, query: &str, sources: &[String], checked_at: Option<i64>) -> Result<i64> {
        let id = self.add_feed(query, sources)?;
        self.conn.execute("UPDATE feeds SET sources=?2, checked_at=?3 WHERE id=?1", params![id, sources.join(","), checked_at])?;
        Ok(id)
    }

    /// A found paper as another device has it: added if new, its seen and dismissed marks set.
    pub fn put_feed_item(&self, it: &FeedItem) -> Result<()> {
        self.add_feed_item(it)?;
        self.conn.execute(
            "UPDATE feed_items SET seen=?3, dismissed=?4 WHERE feed_id=?1 AND ident=?2 AND (seen IS NOT ?3 OR dismissed IS NOT ?4)",
            params![it.feed_id, it.ident, it.seen as i64, it.dismissed as i64],
        )?;
        Ok(())
    }

    /// A followed topic by its words.
    pub fn feed_by_query(&self, query: &str) -> Result<Option<Feed>> {
        Ok(self.feeds()?.into_iter().find(|f| f.query == query))
    }

    /// Everything a feed found, dismissed too, newest first.
    pub fn items_of_feed(&self, feed_id: i64) -> Result<Vec<FeedItem>> {
        let mut st = self.conn.prepare(
            "SELECT id, feed_id, ident, title, authors, date, source, abstract, url, seen, dismissed, found_at FROM feed_items
             WHERE feed_id = ?1 ORDER BY date DESC, found_at DESC, id DESC",
        )?;
        let v = st
            .query_map([feed_id], Self::feed_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The database's change counter: differs whenever any connection committed a write.
    pub fn data_version(&self) -> i64 {
        self.conn.query_row("PRAGMA data_version", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn key_taken(&self, key: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM papers WHERE key = ?1", [key], |_| Ok(())).optional()?.is_some())
    }

    pub fn find_by_doi(&self, doi: &str) -> Result<Option<Paper>> {
        let id: Option<i64> = self.conn.query_row("SELECT id FROM papers WHERE doi = ?1 COLLATE NOCASE", [doi], |r| r.get(0)).optional()?;
        id.map(|id| self.paper(id)).transpose()
    }

    pub fn find_by_key(&self, key: &str) -> Result<Option<Paper>> {
        let id: Option<i64> = self.conn.query_row("SELECT id FROM papers WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        id.map(|id| self.paper(id)).transpose()
    }

    /// Insert a new paper (its `id` is ignored) and return its id.
    /// The paper with this key, or the one that had it before its key changed.
    pub fn find_by_any_key(&self, key: &str) -> Result<Option<Paper>> {
        if let Some(p) = self.find_by_key(key)? {
            return Ok(Some(p));
        }
        let id: Option<i64> = self.conn.query_row("SELECT paper_id FROM former_keys WHERE key=?1", [key], |r| r.get(0)).optional()?;
        id.map(|id| self.paper(id)).transpose()
    }

    /// The keys a paper had before.
    pub fn former_keys(&self, id: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT key FROM former_keys WHERE paper_id=?1 ORDER BY key")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The files the home base has for a paper.
    pub fn home_files(&self, id: i64) -> Result<Vec<crate::sync::FileRef>> {
        let mut st = self.conn.prepare("SELECT path, hash, size FROM home_files WHERE paper_id=?1 ORDER BY path")?;
        let v = st.query_map([id], |r| Ok(crate::sync::FileRef { path: r.get(0)?, hash: r.get(1)?, size: r.get::<_, i64>(2)? as u64 }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn set_home_files(&self, id: i64, files: &[crate::sync::FileRef]) -> Result<()> {
        self.conn.execute("DELETE FROM home_files WHERE paper_id=?1", [id])?;
        for f in files {
            self.conn.execute("INSERT OR REPLACE INTO home_files (paper_id, path, hash, size) VALUES (?1, ?2, ?3, ?4)", params![id, f.path, f.hash, f.size as i64])?;
        }
        Ok(())
    }

    /// What every paper is known by.
    pub fn paper_ids(&self) -> Result<Vec<crate::homebase::PaperId>> {
        let mut st = self.conn.prepare("SELECT key, doi, pdf_hash FROM papers ORDER BY key")?;
        let v = st.query_map([], |r| Ok(crate::homebase::PaperId { key: r.get(0)?, doi: r.get(1)?, pdf: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn paper_count(&self) -> Result<usize> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM papers", [], |r| r.get::<_, i64>(0))? as usize)
    }

    pub fn insert(&self, p: &Paper) -> Result<i64> {
        let t = now();
        self.conn.execute(
            "INSERT INTO papers (id, key, doi, title, authors, year, venue, abstract, url, pdf, source, status, status_detail, summary, user_notes, starred, added_at, updated_at, read_state)
             VALUES (1 + MAX((SELECT COALESCE(MAX(id), 0) FROM papers), COALESCE((SELECT CAST(value AS INTEGER) FROM sync_meta WHERE key = 'last_paper_id'), 0)), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16, ?17)",
            params![
                p.key,
                p.doi,
                p.title,
                serde_json::to_string(&p.authors)?,
                p.year,
                p.venue,
                p.abstract_,
                p.url,
                p.pdf,
                p.source,
                p.status.as_str(),
                p.status_detail,
                p.summary.as_ref().map(serde_json::to_string).transpose()?,
                p.user_notes,
                p.starred as i64,
                t,
                // New papers start on the reading list.
                if p.read_state == ReadState::None { ReadState::ToRead.as_str() } else { p.read_state.as_str() }
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        for tag in &p.tags {
            self.add_tag(id, tag, false)?;
        }
        self.reindex(id)?;
        Ok(id)
    }

    /// Write the pipeline's columns of `p` back. The person's own fields (notes, star) are left
    /// alone: they change through `set_user_notes` / `set_starred` while a paper is being read,
    /// and a pipeline holding an older copy must not undo them.
    /// Write a paper's record. Fails if it was removed meanwhile.
    pub fn update(&self, p: &Paper) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE papers SET key=?2, doi=?3, title=?4, authors=?5, year=?6, venue=?7, abstract=?8, url=?9, pdf=?10, source=?11,
             status=?12, status_detail=?13, summary=?14, updated_at=?15 WHERE id=?1",
            params![
                p.id,
                p.key,
                p.doi,
                p.title,
                serde_json::to_string(&p.authors)?,
                p.year,
                p.venue,
                p.abstract_,
                p.url,
                p.pdf,
                p.source,
                p.status.as_str(),
                p.status_detail,
                p.summary.as_ref().map(serde_json::to_string).transpose()?,
                now()
            ],
        )?;
        ensure!(n == 1, "{} was removed from the library", p.display_title());
        self.reindex(p.id)?;
        Ok(())
    }

    pub fn set_status(&self, id: i64, status: Status, detail: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE papers SET status=?2, status_detail=?3, updated_at=?4 WHERE id=?1", params![id, status.as_str(), detail, now()])?;
        Ok(())
    }

    /// Log a change to a paper whose files changed and whose record didn't.
    pub fn touch(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE papers SET updated_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    pub fn personal(&self, id: i64) -> Result<Personal> {
        let mut st = self.conn.prepare_cached("SELECT starred, read_state, user_notes, updated_at FROM papers WHERE id=?1")?;
        Ok(st.query_row([id], |r| Ok(Personal {
            id,
            starred: r.get(0)?,
            read_state: ReadState::parse(&r.get::<_, String>(1)?),
            notes: r.get(2)?,
            updated_at: r.get(3)?,
        }))?)
    }

    pub fn set_starred(&self, id: i64, starred: bool) -> Result<()> {
        self.conn.execute("UPDATE papers SET starred=?2 WHERE id=?1", params![id, starred as i64])?;
        Ok(())
    }

    pub fn set_read_state(&self, id: i64, state: ReadState) -> Result<()> {
        self.conn.execute("UPDATE papers SET read_state=?2 WHERE id=?1", params![id, state.as_str()])?;
        Ok(())
    }

    /// Remember a local PDF's content hash, to spot the same file added twice.
    pub fn set_pdf_hash(&self, id: i64, hash: &str) -> Result<()> {
        self.conn.execute("UPDATE papers SET pdf_hash=?2 WHERE id=?1", params![id, hash])?;
        Ok(())
    }

    /// Papers with a PDF but no fingerprint yet: `(id, pdf path)`.
    pub fn papers_without_hash(&self) -> Result<Vec<(i64, String)>> {
        let mut st = self.conn.prepare("SELECT id, pdf FROM papers WHERE pdf IS NOT NULL AND pdf_hash IS NULL")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn find_by_hash(&self, hash: &str) -> Result<Option<Paper>> {
        let id: Option<i64> = self.conn.query_row("SELECT id FROM papers WHERE pdf_hash = ?1", [hash], |r| r.get(0)).optional()?;
        id.map(|id| self.paper(id)).transpose()
    }

    /// Keep the date a paper first entered a library (an imported paper).
    pub fn set_added_at(&self, id: i64, t: i64) -> Result<()> {
        self.conn.execute("UPDATE papers SET added_at=?2 WHERE id=?1", params![id, t])?;
        Ok(())
    }

    /// Run `f` in one transaction: all of it is kept, or, on an error, none of it.
    pub fn transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        // Roll back on early return, unwinding, or a failed COMMIT.
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let value = f()?;
        tx.commit()?;
        Ok(value)
    }

    pub fn set_user_notes(&self, id: i64, notes: &str) -> Result<()> {
        self.conn.execute("UPDATE papers SET user_notes=?2, updated_at=?3 WHERE id=?1", params![id, notes, now()])?;
        self.reindex(id)
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM papers WHERE id=?1", [id])?;
        self.conn.execute("DELETE FROM papers_fts WHERE rowid=?1", [id])?;
        self.unindex_text(id)
    }

    pub fn paper(&self, id: i64) -> Result<Paper> {
        let mut p = self.conn.query_row(&format!("SELECT {COLS} FROM papers WHERE id = ?1"), [id], paper_row).with_context(|| format!("paper {id}"))?;
        p.tags = self.tags_of(id)?;
        p.collections = self.collections_of(id)?;
        Ok(p)
    }

    /// Every paper, newest first, with tags and collections.
    pub fn papers(&self) -> Result<Vec<Paper>> {
        self.read_papers(None)
    }

    /// Read-only list for a browser. The summaries are returned separately; never
    /// write the projected papers back. Mutations use full rows from `paper`.
    pub fn papers_for_display(&self) -> Result<(Vec<Paper>, HashMap<i64, DeferredSummary>)> {
        let mut summaries = HashMap::new();
        let papers = self.read_papers(Some(&mut summaries))?;
        Ok((papers, summaries))
    }

    fn read_papers(&self, mut deferred: Option<&mut HashMap<i64, DeferredSummary>>) -> Result<Vec<Paper>> {
        let mut st = self.conn.prepare(&format!("SELECT {COLS} FROM papers ORDER BY added_at DESC, id DESC"))?;
        let mut out: Vec<Paper> = st.query_map([], |r| read_row(r, deferred.as_deref_mut()))?.collect::<rusqlite::Result<_>>()?;
        let mut tags = self.conn.prepare("SELECT paper_id, tag FROM tags ORDER BY auto, tag")?;
        let by_id: std::collections::HashMap<i64, usize> = out.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        for r in tags.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, tag) = r?;
            if let Some(&i) = by_id.get(&id) {
                out[i].tags.push(tag);
            }
        }
        let mut cols = self.conn.prepare("SELECT pc.paper_id, c.name FROM paper_collections pc JOIN collections c ON c.id = pc.collection_id ORDER BY c.name")?;
        for r in cols.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, name) = r?;
            if let Some(&i) = by_id.get(&id) {
                out[i].collections.push(name);
            }
        }
        Ok(out)
    }

    /// The papers with every word of `q`, best first: those that have them all in their record,
    /// reading, notes and highlights, then those where the paper's own text has some of them.
    pub fn search(&self, q: &str) -> Result<Vec<Hit>> {
        let words = fts_words(q);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let ids = |sql: &str, q: &str| -> Result<Vec<i64>> { Ok(self.conn.prepare_cached(sql)?.query_map([q], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?) };
        let mut hits: Vec<Hit> = ids("SELECT rowid FROM papers_fts WHERE papers_fts MATCH ?1 ORDER BY bm25(papers_fts, 10.0, 4.0, 1.0, 6.0)", &words.join(" "))?.into_iter().map(|id| Hit { id, in_text: false }).collect();
        // A word may be in the title and the next one only in the text.
        let mut all: Option<HashSet<i64>> = None;
        for w in &words {
            let mut with: HashSet<i64> = ids("SELECT rowid FROM texts_fts WHERE texts_fts MATCH ?1", w)?.into_iter().collect();
            with.extend(ids("SELECT rowid FROM papers_fts WHERE papers_fts MATCH ?1", w)?);
            all = Some(match all {
                Some(had) => had.intersection(&with).copied().collect(),
                None => with,
            });
        }
        let mut rest = all.unwrap_or_default();
        for h in &hits {
            rest.remove(&h.id);
        }
        if !rest.is_empty() {
            let by_text = ids("SELECT rowid FROM texts_fts WHERE texts_fts MATCH ?1 ORDER BY rank", &words.join(" OR "))?;
            hits.extend(by_text.into_iter().filter(|id| rest.contains(id)).map(|id| Hit { id, in_text: true }));
        }
        Ok(hits)
    }

    /// The papers closest to what `text` is about, best first: those with any of its words, the
    /// rare ones counting most, in their record and reading or in their own text.
    pub fn relevant(&self, text: &str) -> Result<Vec<i64>> {
        let Some(q) = fts_about(text) else { return Ok(Vec::new()) };
        let mut score: HashMap<i64, f64> = HashMap::new();
        // The two indexes' scores don't compare, so their orders are joined (reciprocal ranks).
        // What a paper's title and reading say of it tells more than a word somewhere in it.
        for (weight, sql) in [
            (2.0, "SELECT rowid FROM papers_fts WHERE papers_fts MATCH ?1 ORDER BY bm25(papers_fts, 10.0, 4.0, 1.0, 6.0), rowid DESC"),
            (1.0, "SELECT rowid FROM texts_fts WHERE texts_fts MATCH ?1 ORDER BY rank, rowid DESC"),
        ] {
            let ids: Vec<i64> = self.conn.prepare_cached(sql)?.query_map([&q], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for (rank, id) in ids.into_iter().enumerate() {
                *score.entry(id).or_default() += weight / (60.0 + rank as f64);
            }
        }
        let mut ids: Vec<(i64, f64)> = score.into_iter().collect();
        ids.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
        Ok(ids.into_iter().map(|(id, _)| id).collect())
    }

    /// Which version of its text each paper is indexed with.
    pub(crate) fn texts_indexed(&self) -> Result<HashMap<i64, String>> {
        Ok(self.conn.prepare("SELECT paper_id, stamp FROM texts_indexed")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn paper_keys(&self) -> Result<Vec<(i64, String)>> {
        Ok(self.conn.prepare("SELECT id, key FROM papers")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn index_text(&self, id: i64, text: &str, stamp: &str) -> Result<()> {
        self.transaction(|| {
            self.unindex_text(id)?;
            // Not if the paper was removed meanwhile.
            if self.conn.execute("INSERT INTO texts_indexed (paper_id, stamp) SELECT id, ?2 FROM papers WHERE id = ?1", params![id, stamp])? > 0 {
                self.conn.execute("INSERT INTO texts_fts (rowid, body) VALUES (?1, ?2)", params![id, text])?;
            }
            Ok(())
        })
    }

    pub(crate) fn unindex_text(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM texts_fts WHERE rowid = ?1", [id])?;
        self.conn.execute("DELETE FROM texts_indexed WHERE paper_id = ?1", [id])?;
        Ok(())
    }

    /// Rebuild one paper's full-text row.
    pub fn reindex(&self, id: i64) -> Result<()> {
        let p = self.conn.query_row(&format!("SELECT {COLS} FROM papers WHERE id = ?1"), [id], paper_row).optional()?;
        self.conn.execute("DELETE FROM papers_fts WHERE rowid=?1", [id])?;
        let Some(p) = p else { return Ok(()) };
        let tags = self.tags_of(id)?.join(" ");
        let mut body = String::new();
        for s in [p.abstract_.as_deref().unwrap_or(""), p.venue.as_deref().unwrap_or(""), &p.user_notes] {
            body.push_str(s);
            body.push('\n');
        }
        if let Some(s) = &p.summary {
            for part in [&s.tldr, &s.summary, &s.research_question, &s.methods.overview, &s.results, &s.conclusions, &s.significance, &s.field] {
                body.push_str(part);
                body.push('\n');
            }
            for f in &s.key_findings {
                body.push_str(&f.finding);
                body.push('\n');
            }
            for list in [&s.methods.techniques, &s.methods.datasets, &s.methods.organisms_or_systems, &s.methods.software] {
                body.push_str(&list.join(", "));
                body.push('\n');
            }
        }
        for h in self.highlights_of(id)? {
            body.push_str(&h.quote);
            body.push('\n');
            body.push_str(&h.comment);
            body.push('\n');
        }
        self.conn.execute(
            "INSERT INTO papers_fts (rowid, title, authors, body, tags) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, p.title, p.authors.join(", "), body, tags],
        )?;
        Ok(())
    }

    // Tags.

    pub fn tags_of(&self, id: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT tag FROM tags WHERE paper_id = ?1 ORDER BY auto, tag")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// A paper's tags, each with whether Claude chose it (`true`) or a person did.
    pub fn tags_with_origin(&self, id: i64) -> Result<Vec<(String, bool)>> {
        let mut st = self.conn.prepare("SELECT tag, auto FROM tags WHERE paper_id = ?1 ORDER BY auto, tag")?;
        let v = st.query_map([id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn add_tag(&self, id: i64, tag: &str, auto: bool) -> Result<()> {
        let tag = norm_tag(tag);
        if tag.is_empty() {
            return Ok(());
        }
        // A person adding a tag Claude already chose makes it theirs (kept on re-reading).
        let sql = if auto {
            "INSERT OR IGNORE INTO tags (paper_id, tag, auto) VALUES (?1, ?2, ?3)"
        } else {
            "INSERT INTO tags (paper_id, tag, auto) VALUES (?1, ?2, ?3) ON CONFLICT(paper_id, tag) DO UPDATE SET auto=0"
        };
        self.conn.execute(sql, params![id, tag, auto as i64])?;
        self.reindex(id)
    }

    pub fn remove_tag(&self, id: i64, tag: &str) -> Result<()> {
        self.conn.execute("DELETE FROM tags WHERE paper_id=?1 AND tag=?2", params![id, tag])?;
        self.reindex(id)
    }

    /// Replace the tags the agent chose, keeping the ones a person added.
    pub fn set_auto_tags(&self, id: i64, tags: &[String]) -> Result<()> {
        self.conn.execute("DELETE FROM tags WHERE paper_id=?1 AND auto=1", [id])?;
        for t in tags {
            let t = norm_tag(t);
            if !t.is_empty() {
                self.conn.execute("INSERT OR IGNORE INTO tags (paper_id, tag, auto) VALUES (?1, ?2, 1)", params![id, t])?;
            }
        }
        self.reindex(id)
    }

    /// Rename a tag everywhere; renaming onto an existing tag merges the two.
    pub fn rename_tag(&self, from: &str, to: &str) -> Result<()> {
        let to = norm_tag(to);
        if to.is_empty() || to == from {
            return Ok(());
        }
        let ids: Vec<i64> = {
            let mut st = self.conn.prepare("SELECT paper_id FROM tags WHERE tag=?1")?;
            st.query_map([from], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        // Merging keeps a tag manual when either side was.
        self.conn.execute(
            "INSERT INTO tags (paper_id, tag, auto) SELECT paper_id, ?2, auto FROM tags WHERE tag=?1 AND true
             ON CONFLICT(paper_id, tag) DO UPDATE SET auto=MIN(auto, excluded.auto)",
            params![from, to],
        )?;
        self.conn.execute("DELETE FROM tags WHERE tag=?1", [from])?;
        for id in ids {
            self.reindex(id)?;
        }
        Ok(())
    }

    pub fn delete_tag(&self, tag: &str) -> Result<()> {
        let ids: Vec<i64> = {
            let mut st = self.conn.prepare("SELECT paper_id FROM tags WHERE tag=?1")?;
            st.query_map([tag], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        self.conn.execute("DELETE FROM tags WHERE tag=?1", [tag])?;
        for id in ids {
            self.reindex(id)?;
        }
        Ok(())
    }

    /// Every tag with how many papers carry it, most used first.
    pub fn tag_counts(&self) -> Result<Vec<TagCount>> {
        let mut st = self.conn.prepare("SELECT tag, COUNT(*) FROM tags GROUP BY tag ORDER BY COUNT(*) DESC, tag")?;
        let v = st.query_map([], |r| Ok(TagCount { tag: r.get(0)?, count: r.get::<_, i64>(1)? as usize }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // Collections.

    pub fn collections(&self) -> Result<Vec<Collection>> {
        let mut st = self.conn.prepare(
            "SELECT c.id, c.name, COUNT(pc.paper_id) FROM collections c LEFT JOIN paper_collections pc ON pc.collection_id = c.id GROUP BY c.id ORDER BY c.name COLLATE NOCASE",
        )?;
        let v = st.query_map([], |r| Ok(Collection { id: r.get(0)?, name: r.get(1)?, count: r.get::<_, i64>(2)? as usize }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub(crate) fn has_collection(&self, name: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM collections WHERE name=?1)", [name], |r| r.get(0))?)
    }

    pub fn create_collection(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "a collection needs a name");
        self.conn.execute("INSERT OR IGNORE INTO collections (name, created_at) VALUES (?1, ?2)", params![name, now()])?;
        Ok(self.conn.query_row("SELECT id FROM collections WHERE name=?1", [name], |r| r.get(0))?)
    }

    pub fn rename_collection(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE collections SET name=?2 WHERE id=?1", params![id, name.trim()])?;
        Ok(())
    }

    pub fn delete_collection(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM collections WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn collections_of(&self, id: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT c.name FROM paper_collections pc JOIN collections c ON c.id = pc.collection_id WHERE pc.paper_id=?1 ORDER BY c.name")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn set_in_collection(&self, paper: i64, collection: i64, inside: bool) -> Result<()> {
        if inside {
            self.conn.execute("INSERT OR IGNORE INTO paper_collections (paper_id, collection_id) VALUES (?1, ?2)", params![paper, collection])?;
        } else {
            self.conn.execute("DELETE FROM paper_collections WHERE paper_id=?1 AND collection_id=?2", params![paper, collection])?;
        }
        Ok(())
    }

    // Links.

    /// Add one link, unless it is there already.
    pub fn add_link(&self, src: i64, dst: i64, relation: &str, note: &str) -> Result<()> {
        if src != dst {
            self.conn.execute("INSERT OR IGNORE INTO links (src, dst, relation, note) VALUES (?1, ?2, ?3, ?4)", params![src, dst, relation, note])?;
        }
        Ok(())
    }

    /// Replace the links a paper makes to others.
    pub fn set_links_from(&self, src: i64, links: &[Link]) -> Result<()> {
        self.conn.execute("DELETE FROM links WHERE src=?1", [src])?;
        for l in links.iter().filter(|l| l.dst != src) {
            self.conn.execute("INSERT OR IGNORE INTO links (src, dst, relation, note) VALUES (?1, ?2, ?3, ?4)", params![src, l.dst, l.relation, l.note])?;
        }
        Ok(())
    }

    fn link_row(r: &Row) -> rusqlite::Result<LinkView> {
        Ok(LinkView {
            other_id: r.get(0)?,
            other_key: r.get(1)?,
            other_title: r.get(2)?,
            relation: r.get(3)?,
            note: r.get(4)?,
            outgoing: r.get(5)?,
            other_doi: r.get(6)?,
        })
    }

    /// Links from and to a paper.
    pub fn links_of(&self, id: i64) -> Result<Vec<LinkView>> {
        let mut st = self.conn.prepare_cached(
            "SELECT p.id, p.key, p.title, l.relation, l.note, 1, p.doi FROM links l JOIN papers p ON p.id = l.dst WHERE l.src=?1
             UNION ALL
             SELECT p.id, p.key, p.title, l.relation, l.note, 0, p.doi FROM links l JOIN papers p ON p.id = l.src WHERE l.dst=?1",
        )?;
        Ok(st.query_map([id], Self::link_row)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The desktop needs both directions, but not a query per paper.
    pub fn all_links(&self) -> Result<HashMap<i64, Vec<LinkView>>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.key, p.title, l.relation, l.note, 1, p.doi, l.src FROM links l JOIN papers p ON p.id = l.dst
             UNION ALL
             SELECT p.id, p.key, p.title, l.relation, l.note, 0, p.doi, l.dst FROM links l JOIN papers p ON p.id = l.src",
        )?;
        let mut links = HashMap::<i64, Vec<LinkView>>::new();
        let mut rows = st.query([])?;
        while let Some(row) = rows.next()? {
            links.entry(row.get(7)?).or_default().push(Self::link_row(row)?);
        }
        Ok(links)
    }

    // References (Crossref) and citations inside the library.

    /// Replace a paper's reference list and note that it was fetched.
    pub fn set_refs(&self, id: i64, refs: &[Reference]) -> Result<()> {
        self.conn.execute("DELETE FROM refs WHERE paper_id=?1", [id])?;
        for (i, r) in refs.iter().enumerate() {
            self.conn.execute(
                "INSERT INTO refs (paper_id, idx, doi, text) VALUES (?1, ?2, ?3, ?4)",
                params![id, i as i64, r.doi.as_deref().map(str::to_ascii_lowercase), r.text],
            )?;
        }
        self.conn.execute("UPDATE papers SET refs_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    /// Whether the reference list was ever fetched (an empty list counts).
    pub fn refs_fetched(&self, id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT refs_at IS NOT NULL FROM papers WHERE id=?1", [id], |r| r.get::<_, bool>(0)).optional()?.unwrap_or(false))
    }

    /// A paper's references in order, each with the library paper it points to.
    pub fn refs_of(&self, id: i64) -> Result<Vec<Reference>> {
        let mut st = self.conn.prepare(
            "SELECT r.doi, r.text, (SELECT p.id FROM papers p WHERE p.doi = r.doi COLLATE NOCASE) FROM refs r WHERE r.paper_id=?1 ORDER BY r.idx",
        )?;
        let v = st.query_map([id], |r| Ok(Reference { doi: r.get(0)?, text: r.get(1)?, in_library: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Every citation between two library papers: `(citing, cited)`.
    pub fn citations(&self) -> Result<Vec<(i64, i64)>> {
        let mut st = self.conn.prepare("SELECT DISTINCT r.paper_id, p.id FROM refs r JOIN papers p ON p.doi = r.doi COLLATE NOCASE WHERE r.doi IS NOT NULL AND p.id != r.paper_id")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Library papers that cite this one.
    pub fn cited_by(&self, id: i64) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare("SELECT DISTINCT r.paper_id FROM refs r JOIN papers p ON p.doi = r.doi COLLATE NOCASE WHERE p.id = ?1 AND r.paper_id != ?1")?;
        let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // Highlights.

    pub fn add_highlight(&self, paper: i64, page: usize, quote: &str, comment: &str) -> Result<i64> {
        self.add_highlight_at(paper, page, quote, comment, now())
    }

    /// `add_highlight` keeping the time it was made (an imported highlight).
    pub fn add_highlight_at(&self, paper: i64, page: usize, quote: &str, comment: &str, created_at: i64) -> Result<i64> {
        self.put_highlight(paper, None, page, quote, comment, created_at)
    }

    /// Add a highlight with the id it has on every device (`None`: a new one). A highlight
    /// already here under that id is left as it is. Returns its local id.
    pub fn put_highlight(&self, paper: i64, uid: Option<&str>, page: usize, quote: &str, comment: &str, created_at: i64) -> Result<i64> {
        let uid = uid.map(str::trim).filter(|u| !u.is_empty());
        if let Some(id) = uid.map(|u| self.highlight_id(u)).transpose()?.flatten() {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT INTO highlights (paper_id, uid, page, quote, comment, created_at) VALUES (?1, COALESCE(?2, lower(hex(randomblob(8)))), ?3, ?4, ?5, ?6)",
            params![paper, uid, page as i64, quote.trim(), comment.trim(), created_at],
        )?;
        let id = self.conn.last_insert_rowid();
        self.reindex(paper)?;
        Ok(id)
    }

    /// The local id of the highlight with this device-independent id.
    pub fn highlight_id(&self, uid: &str) -> Result<Option<i64>> {
        Ok(self.conn.query_row("SELECT id FROM highlights WHERE uid=?1", [uid], |r| r.get(0)).optional()?)
    }

    /// Change a highlight's comment; returns its paper.
    pub fn set_highlight_comment(&self, id: i64, comment: &str) -> Result<i64> {
        let paper: i64 = self.conn.query_row("SELECT paper_id FROM highlights WHERE id=?1", [id], |r| r.get(0))?;
        self.conn.execute("UPDATE highlights SET comment=?2 WHERE id=?1", params![id, comment.trim()])?;
        self.reindex(paper)?;
        Ok(paper)
    }

    /// Delete a highlight; returns its paper.
    /// A highlight's id shared by every device.
    pub fn highlight_uid(&self, id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT uid FROM highlights WHERE id=?1", [id], |r| r.get(0)).optional()?)
    }

    /// A new id for a highlight made here.
    pub fn new_uid(&self) -> Result<String> {
        Ok(self.conn.query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?)
    }

    pub fn delete_highlight(&self, id: i64) -> Result<Option<i64>> {
        let paper: Option<i64> = self.conn.query_row("SELECT paper_id FROM highlights WHERE id=?1", [id], |r| r.get(0)).optional()?;
        self.conn.execute("DELETE FROM highlights WHERE id=?1", [id])?;
        if let Some(p) = paper {
            self.reindex(p)?;
        }
        Ok(paper)
    }

    fn highlight_row(r: &Row) -> rusqlite::Result<Highlight> {
        Ok(Highlight { id: r.get(0)?, paper_id: r.get(1)?, page: r.get::<_, i64>(2)? as usize, quote: r.get(3)?, comment: r.get(4)?, created_at: r.get(5)?, uid: r.get::<_, Option<String>>(6)?.unwrap_or_default() })
    }

    /// A paper's highlights in page order.
    pub fn highlights_of(&self, paper: i64) -> Result<Vec<Highlight>> {
        let mut st = self.conn.prepare("SELECT id, paper_id, page, quote, comment, created_at, uid FROM highlights WHERE paper_id=?1 ORDER BY page, id")?;
        let v = st.query_map([paper], Self::highlight_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn all_highlights(&self) -> Result<Vec<Highlight>> {
        let mut st = self.conn.prepare("SELECT id, paper_id, page, quote, comment, created_at, uid FROM highlights ORDER BY paper_id, page, id")?;
        let v = st.query_map([], Self::highlight_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // Earlier readings.

    pub fn push_summary_version(&self, paper: i64, summary: &Summary) -> Result<()> {
        self.conn.execute(
            "INSERT INTO summary_history (paper_id, summary, created_at) VALUES (?1, ?2, ?3)",
            params![paper, serde_json::to_string(summary)?, if summary.generated_at > 0 { summary.generated_at } else { now() }],
        )?;
        Ok(())
    }

    /// Earlier readings of a paper, newest first.
    pub fn summary_versions(&self, paper: i64) -> Result<Vec<SummaryVersion>> {
        let mut st = self.conn.prepare("SELECT id, paper_id, summary, created_at FROM summary_history WHERE paper_id=?1 ORDER BY created_at DESC, id DESC")?;
        let v = st
            .query_map([paper], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)))?
            .filter_map(|r| r.ok())
            .filter_map(|(id, paper_id, json, created_at)| parse_summary(&json).map(|summary| SummaryVersion { id, paper_id, summary, created_at }))
            .collect();
        Ok(v)
    }

    pub fn delete_summary_version(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM summary_history WHERE id=?1", [id])?;
        Ok(())
    }

    // Feeds.

    pub fn feeds(&self) -> Result<Vec<Feed>> {
        let mut st = self.conn.prepare(
            "SELECT f.id, f.query, f.sources, f.checked_at,
                    (SELECT COUNT(*) FROM feed_items i WHERE i.feed_id = f.id AND i.seen = 0 AND i.dismissed = 0)
             FROM feeds f ORDER BY f.query COLLATE NOCASE",
        )?;
        let v = st
            .query_map([], |r| {
                let sources: String = r.get(2)?;
                Ok(Feed {
                    id: r.get(0)?,
                    query: r.get(1)?,
                    sources: sources.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
                    checked_at: r.get(3)?,
                    unseen: r.get::<_, i64>(4)? as usize,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn add_feed(&self, query: &str, sources: &[String]) -> Result<i64> {
        let q = query.trim();
        anyhow::ensure!(!q.is_empty(), "a feed needs search words");
        self.conn.execute("INSERT OR IGNORE INTO feeds (query, sources, created_at) VALUES (?1, ?2, ?3)", params![q, sources.join(","), now()])?;
        Ok(self.conn.query_row("SELECT id FROM feeds WHERE query=?1", [q], |r| r.get(0))?)
    }

    pub fn delete_feed(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM feeds WHERE id=?1", [id])?;
        self.conn.execute("DELETE FROM sync_meta WHERE key=?1", [crate::library::feed_tried(id)])?;
        Ok(())
    }

    /// Have every topic looked at again at the next check.
    pub fn set_feeds_due(&self) -> Result<()> {
        self.conn.execute("UPDATE feeds SET checked_at=NULL", [])?;
        self.conn.execute("DELETE FROM sync_meta WHERE key LIKE 'feed_tried:%'", [])?;
        Ok(())
    }

    pub fn set_feed_checked(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE feeds SET checked_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    /// Store a found paper; false when the feed already had it.
    pub fn add_feed_item(&self, it: &FeedItem) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO feed_items (feed_id, ident, title, authors, date, source, abstract, url, found_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![it.feed_id, it.ident, it.title, it.authors, it.date, it.source, it.abstract_, it.url, now()],
        )?;
        Ok(n > 0)
    }

    fn feed_row(r: &Row) -> rusqlite::Result<FeedItem> {
        Ok(FeedItem {
            id: r.get(0)?,
            feed_id: r.get(1)?,
            ident: r.get(2)?,
            title: r.get(3)?,
            authors: r.get(4)?,
            date: r.get(5)?,
            source: r.get(6)?,
            abstract_: r.get(7)?,
            url: r.get(8)?,
            seen: r.get::<_, i64>(9)? != 0,
            dismissed: r.get::<_, i64>(10)? != 0,
            found_at: r.get(11)?,
        })
    }

    /// Items not dismissed, newest first.
    pub fn feed_items(&self, limit: usize) -> Result<Vec<FeedItem>> {
        self.feed_page(None, 0, limit)
    }

    /// Apply the topic before paging, so a busy topic cannot hide a quieter one.
    pub fn feed_page(&self, topic: Option<i64>, offset: usize, limit: usize) -> Result<Vec<FeedItem>> {
        let mut st = self.conn.prepare(
            "SELECT id, feed_id, ident, title, authors, date, source, abstract, url, seen, dismissed, found_at FROM feed_items
             WHERE dismissed = 0 AND (?1 IS NULL OR feed_id = ?1)
             ORDER BY date DESC, found_at DESC, id DESC LIMIT ?2 OFFSET ?3",
        )?;
        let v = st
            .query_map(params![topic, i64::try_from(limit)?, i64::try_from(offset)?], Self::feed_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// A device's local item ID becomes a stable (topic, identifier) pair on the wire.
    pub fn feed_identity(&self, id: i64) -> Result<Option<(String, String)>> {
        Ok(self.conn.query_row(
            "SELECT f.query, i.ident FROM feed_items i JOIN feeds f ON f.id = i.feed_id WHERE i.id = ?1 AND i.dismissed = 0",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?)
    }

    pub fn mark_feed_items_seen(&self) -> Result<()> {
        self.conn.execute("UPDATE feed_items SET seen=1 WHERE seen=0", [])?;
        Ok(())
    }

    pub fn dismiss_feed_item(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE feed_items SET dismissed=1, seen=1 WHERE id=?1", [id])?;
        Ok(())
    }

    // Watch folder.

    /// Whether a watched file was already taken in at this size and time.
    pub fn watch_seen(&self, path: &str, size: u64, mtime: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM watch_seen WHERE path=?1 AND size=?2 AND mtime=?3", params![path, size as i64, mtime], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub fn mark_watch_seen(&self, path: &str, size: u64, mtime: i64) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO watch_seen (path, size, mtime) VALUES (?1, ?2, ?3)", params![path, size as i64, mtime])?;
        Ok(())
    }

    pub fn link_count(&self) -> Result<usize> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM links", [], |r| r.get::<_, i64>(0))? as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(key: &str, title: &str) -> Paper {
        Paper { key: key.into(), title: title.into(), status: Status::Ready, ..Paper::default() }
    }

    /// The change log after `since`, as `kind:ident` with a `-` for a deletion.
    fn log(db: &Db, since: i64) -> Vec<String> {
        db.changes_since(since, 100).unwrap().into_iter().map(|c| format!("{}{}:{}", if c.deleted { "-" } else { "" }, c.kind, c.ident)).collect()
    }

    #[test]
    fn every_write_is_logged_against_its_record() {
        let db = Db::in_memory().unwrap();
        let a = db.insert(&paper("a2020", "A")).unwrap();
        let b = db.insert(&paper("b2021", "B")).unwrap();
        assert_eq!(log(&db, 0), ["paper:a2020", "paper:b2021"]);

        let mark = db.latest_change().unwrap();
        db.add_tag(a, "genomics", false).unwrap();
        db.add_highlight(a, 1, "a quote", "").unwrap();
        assert_eq!(log(&db, mark), ["paper:a2020"], "a paper's rows are changes to the paper, once each");

        let mark = db.latest_change().unwrap();
        let c = db.create_collection("Thesis").unwrap();
        db.set_in_collection(b, c, true).unwrap();
        db.rename_collection(c, "Chapter 2").unwrap();
        assert_eq!(log(&db, mark), ["-collection:Thesis", "collection:Chapter 2", "paper:b2021"], "a rename reaches the papers in it");

        let mark = db.latest_change().unwrap();
        db.delete(a).unwrap();
        assert_eq!(log(&db, mark), ["-paper:a2020"], "a deletion, and nothing from its rows");

        let before = db.changes_since(0, 100).unwrap();
        assert!(db.compact_changes().unwrap() > 0);
        assert_eq!(db.changes_since(0, 100).unwrap(), before, "compacting keeps what a pull sees");
        assert_eq!(db.changes_since(0, 2).unwrap().len(), 2, "a pull can be paged");
    }

    #[test]
    fn a_removed_papers_id_is_not_used_again() {
        let db = Db::in_memory().unwrap();
        let a = db.insert(&paper("a2020", "A")).unwrap();
        let b = db.insert(&paper("b2021", "B")).unwrap();
        let stale = db.paper(b).unwrap();
        db.delete(b).unwrap();
        db.delete(a).unwrap();
        let c = db.insert(&paper("c2022", "C")).unwrap();
        assert!(c > b, "{c} after {a} and {b}");
        assert!(db.update(&stale).unwrap_err().to_string().contains("was removed"), "a reading that goes on has nowhere to write");
        assert_eq!(db.paper(c).unwrap().title, "C");
    }

    #[test]
    fn pipeline_writes_keep_the_persons_fields() {
        let db = Db::in_memory().unwrap();
        let id = db.insert(&paper("a2020x", "A")).unwrap();
        let mut stale = db.paper(id).unwrap();
        db.set_user_notes(id, "my thoughts").unwrap();
        db.set_starred(id, true).unwrap();
        stale.title = "A, revised".into();
        db.update(&stale).unwrap();
        let p = db.paper(id).unwrap();
        assert_eq!((p.title.as_str(), p.user_notes.as_str(), p.starred), ("A, revised", "my thoughts", true));
    }

    #[test]
    fn a_manual_tag_survives_re_reading() {
        let db = Db::in_memory().unwrap();
        let id = db.insert(&paper("a2020x", "A")).unwrap();
        db.set_auto_tags(id, &["genomics".into(), "rna-seq".into()]).unwrap();
        db.add_tag(id, "genomics", false).unwrap();
        db.set_auto_tags(id, &["proteomics".into()]).unwrap();
        let mut tags = db.tags_of(id).unwrap();
        tags.sort();
        assert_eq!(tags, vec!["genomics", "proteomics"]);
        // Merging an auto tag onto a manual one keeps it manual.
        db.set_auto_tags(id, &["proteomics".into(), "omics".into()]).unwrap();
        db.add_tag(id, "mine", false).unwrap();
        db.rename_tag("omics", "mine").unwrap();
        db.set_auto_tags(id, &[]).unwrap();
        let mut tags = db.tags_of(id).unwrap();
        tags.sort();
        assert_eq!(tags, vec!["genomics", "mine"]);
    }

    #[test]
    fn tags_normalise_and_merge() {
        assert_eq!(norm_tag("  #Single Cell RNA-seq "), "single-cell-rna-seq");
        assert_eq!(norm_tag("CRISPR/Cas9"), "crispr/cas9");
        let db = Db::in_memory().unwrap();
        let a = db.insert(&paper("a2020x", "Alpha")).unwrap();
        let b = db.insert(&paper("b2021y", "Beta")).unwrap();
        db.add_tag(a, "Genomics", false).unwrap();
        db.add_tag(b, "genome", false).unwrap();
        db.add_tag(b, "genomics", true).unwrap();
        db.rename_tag("genome", "genomics").unwrap();
        let counts = db.tag_counts().unwrap();
        assert_eq!(counts, vec![TagCount { tag: "genomics".into(), count: 2 }]);
    }

    #[test]
    fn a_quiet_topic_is_not_hidden_behind_newer_items() {
        let db = Db::in_memory().unwrap();
        let quiet = db.add_feed("quiet", &[]).unwrap();
        let busy = db.add_feed("busy", &[]).unwrap();
        for (i, feed_id) in [quiet, busy, busy].into_iter().enumerate() {
            db.add_feed_item(&FeedItem { feed_id, ident: format!("item{i}"), date: format!("2026-01-0{}", i + 1), ..FeedItem::default() }).unwrap();
        }
        let older = db.feed_page(None, 2, 2).unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].feed_id, quiet);
        assert_eq!(db.feed_page(Some(quiet), 0, 2).unwrap()[0].id, older[0].id);
        assert_eq!(db.feed_identity(older[0].id).unwrap(), Some(("quiet".into(), "item0".into())));
        db.dismiss_feed_item(older[0].id).unwrap();
        assert_eq!(db.feed_identity(older[0].id).unwrap(), None);
        assert!(db.feed_page(Some(quiet), 0, 2).unwrap().is_empty());
    }

    #[test]
    fn the_papers_closest_to_a_question_come_first() {
        let db = Db::in_memory().unwrap();
        let add = |key: &str, title: &str, text: &str| {
            let id = db.insert(&Paper { key: key.into(), title: title.into(), status: Status::Ready, ..Paper::default() }).unwrap();
            db.reindex(id).unwrap();
            db.index_text(id, text, "1").unwrap();
            id
        };
        let old = add("a", "Shrinkage of fold changes in RNA-seq", "negative binomial");
        let text_only = add("b", "A gut catalogue", "we applied shrinkage to the counts");
        for i in 0..20 {
            add(&format!("n{i}"), "Which methods the study used for the genome", "methods");
        }
        let found = db.relevant("Which papers used shrinkage of fold changes?").unwrap();
        assert_eq!(found[..2], [old, text_only], "{found:?}");
        assert!(db.relevant("which of the papers?").unwrap().is_empty(), "nothing it is about");
        assert!(db.relevant("\"NEAR( * OR -").unwrap().len() <= 22, "typed signs are no query");
    }

    #[test]
    fn a_search_finds_every_match() {
        let db = Db::in_memory().unwrap();
        for i in 0..501 {
            db.insert(&paper(&format!("paper{i}"), "Expression")).unwrap();
        }
        assert_eq!(db.search("expression").unwrap().len(), 501);
    }

    #[test]
    fn browsing_defers_decoding_without_mixing_snapshot_versions() {
        let db = Db::in_memory().unwrap();
        let mut p = paper("study", "A study");
        p.summary = Some(Summary { tldr: "original".into(), ..Summary::default() });
        let id = db.insert(&p).unwrap();
        let (rows, summaries) = db.papers_for_display().unwrap();
        assert!(rows[0].summary.is_none());
        let deferred = &summaries[&id];
        assert!(deferred.parsed.get().is_none());
        let mut newer = db.paper(id).unwrap();
        newer.summary.as_mut().unwrap().tldr = "changed".into();
        db.update(&newer).unwrap();
        assert_eq!(deferred.get(), p.summary.as_ref());
        assert!(deferred.json.take().is_none());
        assert_eq!(deferred.get(), p.summary.as_ref());
        assert_eq!(db.papers().unwrap()[0].summary, newer.summary);
    }

    #[test]
    fn search_finds_summary_text_and_links_go_both_ways() {
        let db = Db::in_memory().unwrap();
        let mut p = paper("smith2020crispr", "Gene editing in plants");
        p.summary = Some(Summary { tldr: "Base editors raise yield in rice".into(), ..Summary::default() });
        let a = db.insert(&p).unwrap();
        let b = db.insert(&paper("doe2022wheat", "Wheat genomes")).unwrap();
        assert_eq!(db.search("rice edit").unwrap(), [Hit { id: a, in_text: false }]);
        assert!(db.search("banana").unwrap().is_empty());
        db.set_links_from(b, &[Link { src: b, dst: a, relation: "builds-on".into(), note: "uses the same editor".into() }]).unwrap();
        let from_a = db.links_of(a).unwrap();
        assert_eq!(from_a.len(), 1);
        assert!(!from_a[0].outgoing);
        assert_eq!(from_a[0].other_key, "doe2022wheat");
        let all = db.all_links().unwrap();
        assert_eq!(all[&a], from_a);
        assert_eq!(all[&b], db.links_of(b).unwrap());
    }

    #[test]
    fn collections_count_members() {
        let db = Db::in_memory().unwrap();
        let a = db.insert(&paper("a", "A")).unwrap();
        let c = db.create_collection("Thesis ch.2").unwrap();
        db.set_in_collection(a, c, true).unwrap();
        assert_eq!(db.collections().unwrap()[0].count, 1);
        assert_eq!(db.paper(a).unwrap().collections, vec!["Thesis ch.2".to_string()]);
        db.delete(a).unwrap();
        assert_eq!(db.collections().unwrap()[0].count, 0);
    }

    #[test]
    fn a_library_of_a_newer_format_is_left_alone() {
        let path = std::env::temp_dir().join(format!("papyrus-format-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // One from before formats were counted, and one of today's.
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE old (x)").unwrap();
        for _ in 0..2 {
            assert_eq!(format_of(&Db::open(&path).unwrap().conn).unwrap(), FORMAT);
        }
        Connection::open(&path).unwrap().execute_batch(&format!("DROP TABLE outbox; PRAGMA user_version = {}", FORMAT + 1)).unwrap();
        let e = Db::open(&path).err().expect("not opened").to_string();
        assert!(e.contains("newer Papyrus"), "{e}");
        let conn = Connection::open(&path).unwrap();
        assert!(!conn.prepare("SELECT 1 FROM sqlite_master WHERE name = 'outbox'").unwrap().exists([]).unwrap(), "nothing was written to it");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn edits_waiting_from_an_older_papyrus_gain_ids() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE outbox (seq INTEGER PRIMARY KEY AUTOINCREMENT, op TEXT NOT NULL, at INTEGER NOT NULL);
             INSERT INTO outbox (op, at) VALUES ('a', 1), ('b', 2);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap();
        let db = Db { conn };
        assert_eq!(db.outbox().unwrap(), [(1, "a".to_string()), (2, "b".to_string())]);
        db.outbox_push("c").unwrap();
        let ids = db.outbox_ids().unwrap();
        assert!(ids.values().all(|id| id.len() == 16) && ids[&1] != ids[&2] && ids.len() == 3, "{ids:?}");
    }
}
