//! The SQLite index: papers, tags, collections, links and a full-text index over all of them.
//! One connection per thread; WAL mode so the app and the CLI can share the file.

use crate::model::{Collection, Link, LinkView, Paper, Status, Summary, TagCount};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;

pub struct Db {
    conn: Connection,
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
CREATE VIRTUAL TABLE IF NOT EXISTS papers_fts USING fts5(title, authors, body, tags, tokenize = 'porter unicode61');
"#;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

const COLS: &str = "id, key, doi, title, authors, year, venue, abstract, url, pdf, source, status, status_detail, summary, user_notes, starred, added_at, updated_at";

fn paper_row(r: &Row) -> rusqlite::Result<Paper> {
    let authors: String = r.get(4)?;
    let summary: Option<String> = r.get(13)?;
    let status: String = r.get(11)?;
    Ok(Paper {
        id: r.get(0)?,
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
        summary: summary.and_then(|s| serde_json::from_str::<Summary>(&s).ok()),
        user_notes: r.get(14)?,
        starred: r.get::<_, i64>(15)? != 0,
        added_at: r.get(16)?,
        updated_at: r.get(17)?,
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
fn fts_query(q: &str) -> Option<String> {
    let words: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"*", w.replace('"', "")))
        .collect();
    if words.is_empty() { None } else { Some(words.join(" ")) }
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Db { conn })
    }

    pub fn in_memory() -> Result<Db> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Db { conn })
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
    pub fn insert(&self, p: &Paper) -> Result<i64> {
        let t = now();
        self.conn.execute(
            "INSERT INTO papers (key, doi, title, authors, year, venue, abstract, url, pdf, source, status, status_detail, summary, user_notes, starred, added_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)",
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
                t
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
    pub fn update(&self, p: &Paper) -> Result<()> {
        self.conn.execute(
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
        self.reindex(p.id)?;
        Ok(())
    }

    pub fn set_status(&self, id: i64, status: Status, detail: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE papers SET status=?2, status_detail=?3, updated_at=?4 WHERE id=?1", params![id, status.as_str(), detail, now()])?;
        Ok(())
    }

    pub fn set_starred(&self, id: i64, starred: bool) -> Result<()> {
        self.conn.execute("UPDATE papers SET starred=?2 WHERE id=?1", params![id, starred as i64])?;
        Ok(())
    }

    pub fn set_user_notes(&self, id: i64, notes: &str) -> Result<()> {
        self.conn.execute("UPDATE papers SET user_notes=?2, updated_at=?3 WHERE id=?1", params![id, notes, now()])?;
        self.reindex(id)
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM papers WHERE id=?1", [id])?;
        self.conn.execute("DELETE FROM papers_fts WHERE rowid=?1", [id])?;
        Ok(())
    }

    pub fn paper(&self, id: i64) -> Result<Paper> {
        let mut p = self.conn.query_row(&format!("SELECT {COLS} FROM papers WHERE id = ?1"), [id], paper_row).with_context(|| format!("paper {id}"))?;
        p.tags = self.tags_of(id)?;
        p.collections = self.collections_of(id)?;
        Ok(p)
    }

    /// Every paper, newest first, with tags and collections.
    pub fn papers(&self) -> Result<Vec<Paper>> {
        let mut st = self.conn.prepare(&format!("SELECT {COLS} FROM papers ORDER BY added_at DESC, id DESC"))?;
        let mut out: Vec<Paper> = st.query_map([], paper_row)?.collect::<rusqlite::Result<_>>()?;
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

    /// Ids of papers matching a full-text query, best first.
    pub fn search(&self, q: &str, limit: usize) -> Result<Vec<i64>> {
        let Some(q) = fts_query(q) else { return Ok(Vec::new()) };
        let mut st = self.conn.prepare("SELECT rowid FROM papers_fts WHERE papers_fts MATCH ?1 ORDER BY bm25(papers_fts, 10.0, 4.0, 1.0, 6.0) LIMIT ?2")?;
        let ids = st.query_map(params![q, limit as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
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

    /// Replace the links a paper makes to others.
    pub fn set_links_from(&self, src: i64, links: &[Link]) -> Result<()> {
        self.conn.execute("DELETE FROM links WHERE src=?1", [src])?;
        for l in links.iter().filter(|l| l.dst != src) {
            self.conn.execute("INSERT OR IGNORE INTO links (src, dst, relation, note) VALUES (?1, ?2, ?3, ?4)", params![src, l.dst, l.relation, l.note])?;
        }
        Ok(())
    }

    /// Links from and to a paper.
    pub fn links_of(&self, id: i64) -> Result<Vec<LinkView>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.key, p.title, l.relation, l.note, 1 FROM links l JOIN papers p ON p.id = l.dst WHERE l.src=?1
             UNION ALL
             SELECT p.id, p.key, p.title, l.relation, l.note, 0 FROM links l JOIN papers p ON p.id = l.src WHERE l.dst=?1",
        )?;
        let v = st
            .query_map([id], |r| {
                Ok(LinkView {
                    other_id: r.get(0)?,
                    other_key: r.get(1)?,
                    other_title: r.get(2)?,
                    relation: r.get(3)?,
                    note: r.get(4)?,
                    outgoing: r.get::<_, i64>(5)? != 0,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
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
    fn search_finds_summary_text_and_links_go_both_ways() {
        let db = Db::in_memory().unwrap();
        let mut p = paper("smith2020crispr", "Gene editing in plants");
        p.summary = Some(Summary { tldr: "Base editors raise yield in rice".into(), ..Summary::default() });
        let a = db.insert(&p).unwrap();
        let b = db.insert(&paper("doe2022wheat", "Wheat genomes")).unwrap();
        assert_eq!(db.search("rice edit", 10).unwrap(), vec![a]);
        assert!(db.search("banana", 10).unwrap().is_empty());
        db.set_links_from(b, &[Link { src: b, dst: a, relation: "builds-on".into(), note: "uses the same editor".into() }]).unwrap();
        let from_a = db.links_of(a).unwrap();
        assert_eq!(from_a.len(), 1);
        assert!(!from_a[0].outgoing);
        assert_eq!(from_a[0].other_key, "doe2022wheat");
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
}
