//! What a home base and its devices send each other.
//!
//! - A **pull** ([`Library::changes`]) gives each record changed since a point in the change
//!   log as it stands now: a paper with all that hangs off it, a collection, a followed topic.
//!   Deletions come as deletions.
//! - A **push** is a list of [`Op`]s, a device's own edits and requests in the order it made
//!   them. The home base applies them ([`apply`]) through the same functions the app uses; the
//!   last one to arrive wins.
//!
//! Records are named by ids that are the same everywhere: a paper's key, a collection's name,
//! a topic's words, a highlight's `uid`. Local row ids never leave the device.

use crate::archive::Record;
use crate::db::now;
use crate::library::{Library, content_hash};
use crate::model::{FeedItem, Paper, ReadState, Status};
use crate::queue::{Done, Job, Outcome, Queue, Running, View, settle};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// The version of what goes over the wire; a device and a home base must agree on it.
pub const PROTOCOL: u32 = 1;

/// One page of a pull.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    pub changes: Vec<Change>,
    /// Where the next pull starts (`since`).
    pub latest: i64,
    /// More changes wait: pull again from `latest`.
    pub more: bool,
    /// The run of the home base that said so (see [`Library::begin_run`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub run: String,
}

/// A run of a home base, and the last change there was when it began.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Run {
    id: String,
    from: i64,
}

/// How many runs are remembered. A device away for longer joins again, which loses nothing.
const RUNS_KEPT: usize = 500;

/// A record as it stands now, or its deletion.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub seq: i64,
    /// `paper`, `collection` or `feed`.
    pub kind: String,
    /// The paper's key, the collection's name, the topic's words.
    pub id: String,
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paper: Option<PaperState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed: Option<FeedState>,
}

/// A paper with everything a device keeps of it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PaperState {
    #[serde(flatten)]
    pub record: Record,
    pub status: Option<Status>,
    pub status_detail: Option<String>,
    pub updated_at: i64,
    /// Keys it had before: a device that has it under one of them keeps its copy, renamed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
    /// Its files (PDF, extracted text, figures), to fetch the ones a device lacks.
    pub files: Vec<FileRef>,
}

/// A file of the library, by its path inside the library folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileRef {
    pub path: String,
    /// [`content_hash`] of its bytes.
    pub hash: String,
    pub size: u64,
}

/// A followed topic and what it found.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedState {
    pub query: String,
    pub sources: Vec<String>,
    pub checked_at: Option<i64>,
    pub items: Vec<FeedItem>,
}

/// An edit or a request a device sends. Each names its records by their shared ids.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Add a paper by DOI, arXiv id or link; it is read next.
    AddPaper { input: String },
    RemovePaper { key: String },
    Star { key: String, on: bool },
    SetReadState { key: String, state: ReadState },
    SetNotes {
        key: String,
        notes: String,
        /// The notes this edit was made to: changes made elsewhere since then are kept.
        /// Without it (from an older Papyrus) `notes` replaces what is there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
    AddTag { key: String, tag: String },
    RemoveTag { key: String, tag: String },
    RenameTag { from: String, to: String },
    DeleteTag { tag: String },
    AddCollection { name: String },
    RenameCollection { from: String, to: String },
    DeleteCollection { name: String },
    SetInCollection { key: String, collection: String, inside: bool },
    AddHighlight {
        key: String,
        /// The highlight's `uid`, made by the device.
        id: String,
        page: usize,
        quote: String,
        #[serde(default)]
        comment: String,
        #[serde(default)]
        created_at: i64,
    },
    SetHighlightComment { id: String, comment: String },
    DeleteHighlight { id: String },
    /// Delete the saved comparison of these papers with this focus.
    DeleteComparison {
        papers: Vec<String>,
        #[serde(default)]
        focus: String,
    },
    /// Bring back an earlier reading, named by when it was made.
    RestoreReading { key: String, created_at: i64 },
    AddFeed { query: String, sources: Vec<String> },
    DeleteFeed { query: String },
    DismissFeedItem { query: String, ident: String },
    MarkFeedsSeen,
    /// Look for new papers on every followed topic now.
    CheckFeeds,
    /// Read papers that wait unread, or read again ones that failed.
    Read { keys: Vec<String> },
    /// Read again from the saved text, with this model and effort (empty: the home base's).
    Reread {
        key: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        effort: String,
    },
    /// Stop reading a paper, or take it out of the queue.
    Stop { key: String },
    Unqueue { keys: Vec<String> },
    ReadNext { key: String },
    Pause { paused: bool },
}

impl Op {
    /// Pass each paper's key it names through `to`, leaving out those it gives nothing for.
    /// Returns whether the op still has something to do.
    pub fn map_keys(&mut self, to: &mut impl FnMut(&str) -> Option<String>) -> bool {
        match self {
            Op::RemovePaper { key }
            | Op::Star { key, .. }
            | Op::SetReadState { key, .. }
            | Op::SetNotes { key, .. }
            | Op::AddTag { key, .. }
            | Op::RemoveTag { key, .. }
            | Op::SetInCollection { key, .. }
            | Op::AddHighlight { key, .. }
            | Op::RestoreReading { key, .. }
            | Op::Reread { key, .. }
            | Op::Stop { key }
            | Op::ReadNext { key } => match to(key) {
                Some(k) => *key = k,
                None => return false,
            },
            Op::Read { keys } | Op::Unqueue { keys } => {
                *keys = keys.iter().filter_map(|k| to(k)).collect();
                return !keys.is_empty();
            }
            // It keeps the keys of papers that are gone: without them it would name another one.
            Op::DeleteComparison { papers, .. } => {
                for k in papers {
                    if let Some(now) = to(k) {
                        *k = now;
                    }
                }
            }
            Op::AddPaper { .. }
            | Op::RenameTag { .. }
            | Op::DeleteTag { .. }
            | Op::AddCollection { .. }
            | Op::RenameCollection { .. }
            | Op::DeleteCollection { .. }
            | Op::SetHighlightComment { .. }
            | Op::DeleteHighlight { .. }
            | Op::AddFeed { .. }
            | Op::DeleteFeed { .. }
            | Op::DismissFeedItem { .. }
            | Op::MarkFeedsSeen
            | Op::CheckFeeds
            | Op::Pause { .. } => {}
        }
        true
    }

    /// What it does, for the person: "Add 10.1101/…", "Star li2013aligning".
    pub fn line(&self) -> String {
        let n = |keys: &[String]| if let [k] = keys { k.clone() } else { format!("{} papers", keys.len()) };
        match self {
            Op::AddPaper { input } => format!("Add {input}"),
            Op::RemovePaper { key } => format!("Remove {key}"),
            Op::Star { key, on } => format!("{} {key}", if *on { "Star" } else { "Unstar" }),
            Op::SetReadState { key, state } => format!("Mark {key}: {}", state.label()),
            Op::SetNotes { key, .. } => format!("Notes on {key}"),
            Op::AddTag { key, tag } => format!("Tag {key} #{tag}"),
            Op::RemoveTag { key, tag } => format!("Take #{tag} off {key}"),
            Op::RenameTag { from, to } => format!("Rename #{from} to #{to}"),
            Op::DeleteTag { tag } => format!("Delete the tag #{tag}"),
            Op::AddCollection { name } => format!("New collection {name}"),
            Op::RenameCollection { from, to } => format!("Rename the collection {from} to {to}"),
            Op::DeleteCollection { name } => format!("Delete the collection {name}"),
            Op::SetInCollection { key, collection, inside } => if *inside { format!("Put {key} in {collection}") } else { format!("Take {key} out of {collection}") },
            Op::AddHighlight { key, page, .. } => format!("Highlight in {key}, p. {}", page + 1),
            Op::SetHighlightComment { .. } => "Comment on a highlight".into(),
            Op::DeleteHighlight { .. } => "Delete a highlight".into(),
            Op::DeleteComparison { papers, .. } => format!("Delete the comparison of {}", n(papers)),
            Op::RestoreReading { key, .. } => format!("Restore an earlier reading of {key}"),
            Op::AddFeed { query, .. } => format!("Follow “{query}”"),
            Op::DeleteFeed { query } => format!("Stop following “{query}”"),
            Op::DismissFeedItem { ident, .. } => format!("Dismiss {ident}"),
            Op::MarkFeedsSeen => "Mark new papers seen".into(),
            Op::CheckFeeds => "Check for new papers".into(),
            Op::Read { keys } => format!("Read {}", n(keys)),
            Op::Reread { key, .. } => format!("Read {key} again"),
            Op::Stop { key } => format!("Stop reading {key}"),
            Op::Unqueue { keys } => format!("Don't read {}", n(keys)),
            Op::ReadNext { key } => format!("Read {key} next"),
            Op::Pause { paused } => if *paused { "Pause the queue".into() } else { "Resume the queue".into() },
        }
    }
}

/// The home base's reading queue, as it tells its devices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueState {
    pub paused: bool,
    /// Why reading waits for a usage limit to reset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    pub reading: Option<QueueEntry>,
    /// In the order they will be read.
    pub waiting: Vec<QueueEntry>,
    /// Finished since the home base started, newest first.
    pub done: Vec<QueueEntry>,
}

/// A paper in the home base's queue. The model and time are there once it is being read, the
/// outcome (`read`, `failed` or `stopped`) once it is finished.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueEntry {
    pub key: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub effort: String,
    pub seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
}

/// How one op went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Applied {
    pub ok: bool,
    /// It failed for a reason that will pass (a full disk, say), or comes after one that did: the
    /// device keeps it, and sends it again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub later: bool,
    /// The home base's Papyrus is too old to know this edit: the device keeps it until the home
    /// base is updated, and the edits after it go on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The paper an `add_paper` added or found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The notes had been changed at the same place elsewhere: both versions are in them now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kept_both: bool,
}

impl Applied {
    fn done() -> Applied {
        Applied { ok: true, ..Applied::default() }
    }

    fn failed(e: anyhow::Error) -> Applied {
        Applied { ok: false, later: will_pass(&e), error: Some(format!("{e:#}")), ..Applied::default() }
    }
}

/// Whether what went wrong is the machine's trouble rather than the edit's: trying again may work.
fn will_pass(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        if let Some(e) = c.downcast_ref::<rusqlite::Error>() {
            use rusqlite::ErrorCode::*;
            matches!(e.sqlite_error_code(), Some(DiskFull | DatabaseBusy | DatabaseLocked | SystemIoFailure | CannotOpen | ReadOnly | OutOfMemory | PermissionDenied))
        } else if let Some(e) = c.downcast_ref::<std::io::Error>() {
            use std::io::ErrorKind::*;
            !matches!(e.kind(), NotFound | InvalidInput | InvalidData | InvalidFilename | AlreadyExists | UnexpectedEof)
        } else {
            false
        }
    })
}

/// Apply a device's ops in order. One that can't be done (its paper was removed elsewhere, say)
/// is reported and skipped; the rest still apply, so one stale edit never blocks an outbox. At
/// one that fails for a reason that will pass, it stops: sent again after later ones, an old
/// edit would undo a newer.
///
/// `ids` names each op (it may be shorter, or hold empty ones, from an older Papyrus). One done
/// before, whose answer the device didn't get, is answered as it was then and not done again.
///
/// `None` stands for an op this Papyrus doesn't know, from a newer one: it is passed over.
pub fn apply_all(lib: &Library, queue: &Queue, ops: &[Option<Op>], ids: &[String]) -> Vec<Applied> {
    let mut results = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        let Some(op) = op else {
            results.push(Applied { unknown: true, error: Some("The home base's Papyrus is too old for this. Update it".into()), ..Applied::default() });
            continue;
        };
        let id = ids.get(i).map(String::as_str).filter(|id| !id.is_empty());
        let r = once(lib, id, || apply(lib, queue, op)).unwrap_or_else(Applied::failed);
        let stop = r.later;
        results.push(r);
        if stop {
            break;
        }
    }
    results.resize(ops.len(), Applied { later: true, error: Some("An edit before it could not be made yet".into()), ..Applied::default() });
    results
}

/// Do what a device asks under `id`, unless it was done before: then only say again what came of
/// it. What failed for a reason that will pass was not done.
pub fn once(lib: &Library, id: Option<&str>, work: impl FnOnce() -> Result<Applied>) -> Result<Applied> {
    let Some(id) = id else { return work() };
    if let Some(r) = lib.db.edit_made(id)?.and_then(|json| serde_json::from_str(&json).ok()) {
        return Ok(r);
    }
    let r = work().unwrap_or_else(Applied::failed);
    if !r.later && let Err(e) = lib.db.set_edit_made(id, &serde_json::to_string(&r)?) {
        // It is done all the same.
        eprintln!("remembering an edit: {e:#}");
    }
    Ok(r)
}

/// Apply one op.
pub fn apply(lib: &Library, queue: &Queue, op: &Op) -> Result<Applied> {
    let db = &lib.db;
    let paper = |key: &str| -> Result<Paper> { db.find_by_any_key(key)?.ok_or_else(|| anyhow!("No paper {key} in the library")) };
    // Notes in the vault follow the paper.
    let noted = |id: i64| -> Result<Applied> {
        lib.write_note(&db.paper(id)?)?;
        Ok(Applied::done())
    };
    let collection = |name: &str| -> Result<i64> {
        db.collections()?.into_iter().find(|c| c.name == name).map(|c| c.id).ok_or_else(|| anyhow!("No collection {name}"))
    };
    let feed = |query: &str| -> Result<i64> { db.feed_by_query(query)?.map(|f| f.id).ok_or_else(|| anyhow!("No topic {query}")) };
    let highlight = |uid: &str| -> Result<i64> { db.highlight_id(uid)?.ok_or_else(|| anyhow!("No highlight {uid}")) };
    match op {
        Op::AddPaper { input } => {
            let (id, here) = lib.add(input)?;
            if !here {
                queue.push(Job::Process(id));
            }
            Ok(Applied { key: Some(db.paper(id)?.key), ..Applied::done() })
        }
        Op::RemovePaper { key } => {
            // Removing what is gone already is done.
            if let Some(p) = db.find_by_any_key(key)? {
                if !queue.stop(p.id) {
                    queue.remove(&[p.id]);
                }
                lib.remove(p.id)?;
            }
            Ok(Applied::done())
        }
        Op::Star { key, on } => {
            db.set_starred(paper(key)?.id, *on)?;
            Ok(Applied::done())
        }
        Op::SetReadState { key, state } => {
            let id = paper(key)?.id;
            db.set_read_state(id, *state)?;
            noted(id)
        }
        Op::SetNotes { key, notes, base } => {
            let kept_both = lib.edit_notes(paper(key)?.id, base.as_deref(), notes)?;
            Ok(Applied { kept_both, ..Applied::done() })
        }
        Op::AddTag { key, tag } => {
            let id = paper(key)?.id;
            db.add_tag(id, tag, false)?;
            noted(id)
        }
        Op::RemoveTag { key, tag } => {
            let id = paper(key)?.id;
            db.remove_tag(id, tag)?;
            noted(id)
        }
        Op::RenameTag { from, to } => {
            db.rename_tag(from, to)?;
            lib.write_all_notes()?;
            Ok(Applied::done())
        }
        Op::DeleteTag { tag } => {
            db.delete_tag(tag)?;
            lib.write_all_notes()?;
            Ok(Applied::done())
        }
        Op::AddCollection { name } => {
            db.create_collection(name)?;
            Ok(Applied::done())
        }
        Op::RenameCollection { from, to } => {
            db.rename_collection(collection(from)?, to)?;
            lib.write_all_notes()?;
            Ok(Applied::done())
        }
        Op::DeleteCollection { name } => {
            if let Ok(c) = collection(name) {
                db.delete_collection(c)?;
                lib.write_all_notes()?;
            }
            Ok(Applied::done())
        }
        Op::SetInCollection { key, collection: name, inside } => {
            let id = paper(key)?.id;
            // Putting a paper in a collection made on another device: it is made here too.
            let c = if *inside { db.create_collection(name)? } else { collection(name)? };
            db.set_in_collection(id, c, *inside)?;
            noted(id)
        }
        Op::AddHighlight { key, id, page, quote, comment, created_at } => {
            ensure!(!id.trim().is_empty(), "A highlight needs an id");
            let p = paper(key)?.id;
            db.put_highlight(p, Some(id), *page, quote, comment, if *created_at > 0 { *created_at } else { now() })?;
            noted(p)
        }
        Op::SetHighlightComment { id, comment } => {
            let p = db.set_highlight_comment(highlight(id)?, comment)?;
            noted(p)
        }
        Op::DeleteHighlight { id } => match db.highlight_id(id)? {
            Some(h) => match db.delete_highlight(h)? {
                Some(p) => noted(p),
                None => Ok(Applied::done()),
            },
            None => Ok(Applied::done()),
        },
        Op::DeleteComparison { papers, focus } => {
            lib.remove_comparison(papers, focus)?;
            Ok(Applied::done())
        }
        Op::RestoreReading { key, created_at } => {
            let id = paper(key)?.id;
            let v = db.summary_versions(id)?.into_iter().find(|v| v.created_at == *created_at).ok_or_else(|| anyhow!("That earlier reading is gone"))?;
            lib.restore_summary(v.id, id)?;
            Ok(Applied::done())
        }
        Op::AddFeed { query, sources } => {
            db.add_feed(query, sources)?;
            Ok(Applied::done())
        }
        Op::DeleteFeed { query } => {
            if let Ok(f) = feed(query) {
                db.delete_feed(f)?;
            }
            Ok(Applied::done())
        }
        Op::DismissFeedItem { query, ident } => {
            let f = feed(query)?;
            if let Some(item) = db.items_of_feed(f)?.into_iter().find(|i| i.ident == *ident) {
                db.dismiss_feed_item(item.id)?;
            }
            Ok(Applied::done())
        }
        Op::MarkFeedsSeen => {
            db.mark_feed_items_seen()?;
            Ok(Applied::done())
        }
        // The server's upkeep looks at topics that are due.
        Op::CheckFeeds => {
            db.set_feeds_due()?;
            Ok(Applied::done())
        }
        Op::Read { keys } => {
            for key in keys {
                let p = paper(key)?;
                if p.status.busy() && queue.view().place(p.id).is_some() {
                    continue;
                }
                db.set_status(p.id, Status::Queued, None)?;
                queue.push(Job::Process(p.id));
            }
            Ok(Applied::done())
        }
        Op::Reread { key, model, effort } => {
            let p = paper(key)?;
            let model = if model.trim().is_empty() { lib.config.reading_model() } else { model.trim().to_string() };
            let effort = if effort.trim().is_empty() { lib.config.reading_effort() } else { effort.trim().to_string() };
            db.set_status(p.id, Status::Queued, Some("Waiting to be read again"))?;
            queue.push(Job::Reread(p.id, model, effort));
            Ok(Applied::done())
        }
        Op::Stop { key } => {
            let id = paper(key)?.id;
            if !queue.stop(id) {
                queue.remove(&[id]);
                settle(lib, id);
            }
            Ok(Applied::done())
        }
        Op::Unqueue { keys } => {
            let ids: Vec<i64> = keys.iter().filter_map(|k| db.find_by_any_key(k).ok().flatten()).map(|p| p.id).collect();
            for id in queue.remove(&ids) {
                settle(lib, id);
            }
            Ok(Applied::done())
        }
        Op::ReadNext { key } => {
            queue.next(paper(key)?.id);
            Ok(Applied::done())
        }
        Op::Pause { paused } => {
            queue.set_paused(*paused);
            Ok(Applied::done())
        }
    }
}

/// A file as last hashed: its path, size and when it was modified.
type Seen = (PathBuf, u64, SystemTime);

/// File hashes by [`Seen`], so a pull does not read every PDF each time.
static HASHES: Mutex<Option<HashMap<Seen, String>>> = Mutex::new(None);

/// A file's [`FileRef`], `rel` being its path inside the library folder.
pub fn file_ref(root: &Path, rel: &str) -> Result<FileRef> {
    let path = root.join(rel);
    let meta = std::fs::metadata(&path).with_context(|| format!("reading {}", path.display()))?;
    let key = (path.clone(), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
    let mut cache = HASHES.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    let hash = match cache.get(&key) {
        Some(h) => h.clone(),
        None => {
            let h = content_hash(&std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?);
            cache.insert(key, h.clone());
            h
        }
    };
    Ok(FileRef { path: rel.to_string(), hash, size: meta.len() })
}

/// Whether `rel` names a file a device may fetch: one of a paper's files, inside the library.
pub fn shareable(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() >= 2
        && matches!(parts[0], "pdfs" | "text" | "figures")
        && parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.starts_with('.') && !p.contains('\\'))
}

impl Library {
    /// Note that a home base starts serving this library, and give this run of it an id. Devices
    /// remember in which run they last synced, and up to which change.
    pub fn begin_run(&self) -> Result<String> {
        let mut runs = self.runs()?;
        let id = self.db.new_uid()?;
        runs.push(Run { id: id.clone(), from: self.db.latest_change()? });
        runs.drain(..runs.len().saturating_sub(RUNS_KEPT));
        self.db.set_meta("runs", &serde_json::to_string(&runs)?)?;
        Ok(id)
    }

    fn runs(&self) -> Result<Vec<Run>> {
        Ok(self.db.meta("runs")?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    /// Whether this library went back to an earlier state (a backup) since a device synced with
    /// it: up to change `since`, in `run` (empty if the device doesn't know).
    pub fn went_back(&self, run: &str, since: i64) -> Result<bool> {
        if since > self.db.latest_change()? {
            return Ok(true);
        }
        if run.is_empty() {
            return Ok(false);
        }
        let runs = self.runs()?;
        Ok(match runs.iter().position(|r| r.id == run) {
            // What the device saw in that run was there when the next one began.
            Some(i) => runs.get(i + 1).is_some_and(|next| next.from < since),
            None => true,
        })
    }

    /// A queue of this library's papers, as its devices are told it.
    pub fn queue_state(&self, view: &View) -> QueueState {
        let entry = |id: i64| self.db.paper(id).ok().map(|p| QueueEntry { key: p.key.clone(), title: p.display_title().to_string(), ..QueueEntry::default() });
        QueueState {
            paused: view.paused,
            held: view.held.clone(),
            reading: view.running.as_ref().and_then(|r| Some(QueueEntry { model: r.model.clone(), effort: r.effort.clone(), seconds: r.started.elapsed().as_secs(), ..entry(r.id)? })),
            waiting: view.waiting.iter().filter_map(|id| entry(*id)).collect(),
            done: view.done.iter().filter_map(|d| Some(QueueEntry { model: d.model.clone(), effort: d.effort.clone(), seconds: d.took.as_secs(), outcome: Some(d.outcome), ..entry(d.id)? })).collect(),
        }
    }

    /// The home base's queue in terms of this copy's papers; those not here yet are left out.
    pub fn queue_view(&self, q: &QueueState) -> View {
        let id = |e: &QueueEntry| self.db.find_by_any_key(&e.key).ok().flatten().map(|p| p.id);
        let now = Instant::now();
        View {
            paused: q.paused,
            held: q.held.clone(),
            running: q.reading.as_ref().and_then(|e| {
                let started = now.checked_sub(Duration::from_secs(e.seconds)).unwrap_or(now);
                Some(Running { id: id(e)?, started, model: e.model.clone(), effort: e.effort.clone() })
            }),
            waiting: q.waiting.iter().filter_map(id).collect(),
            done: q
                .done
                .iter()
                .filter_map(|e| Some(Done { id: id(e)?, took: Duration::from_secs(e.seconds), model: e.model.clone(), effort: e.effort.clone(), outcome: e.outcome.unwrap_or(Outcome::Read) }))
                .collect(),
        }
    }

    /// The records changed after `since`, at most `limit` of them.
    pub fn changes(&self, since: i64, limit: usize) -> Result<Changes> {
        let limit = limit.max(1);
        let mut logged = self.db.changes_since(since, limit + 1)?;
        let more = logged.len() > limit;
        logged.truncate(limit);
        let latest = logged.last().map_or(since, |c| c.seq);
        let papers = self.db.papers()?;
        let by_id: HashMap<i64, &Paper> = papers.iter().map(|p| (p.id, p)).collect();
        let by_key: HashMap<&str, &Paper> = papers.iter().map(|p| (p.key.as_str(), p)).collect();
        let collections = self.db.collections()?;
        let mut changes = Vec::with_capacity(logged.len());
        for c in logged {
            let mut change = Change { seq: c.seq, kind: c.kind.clone(), id: c.ident.clone(), deleted: c.deleted, ..Change::default() };
            if !c.deleted {
                // A record gone since (renamed, or removed after the change was logged) is a
                // deletion.
                change.deleted = match c.kind.as_str() {
                    "paper" => {
                        change.paper = by_key.get(c.ident.as_str()).map(|p| self.state_of(p, &by_id)).transpose()?;
                        change.paper.is_none()
                    }
                    "feed" => {
                        change.feed = self.feed_state(&c.ident)?;
                        change.feed.is_none()
                    }
                    "collection" => !collections.iter().any(|x| x.name == c.ident),
                    _ => true,
                };
            }
            changes.push(change);
        }
        Ok(Changes { changes, latest, more, run: String::new() })
    }

    /// A paper as a device keeps it, or `None` if there is no paper by that key.
    pub fn paper_state(&self, key: &str) -> Result<Option<PaperState>> {
        let papers = self.db.papers()?;
        let by_id: HashMap<i64, &Paper> = papers.iter().map(|p| (p.id, p)).collect();
        papers.iter().find(|p| p.key == key).map(|p| self.state_of(p, &by_id)).transpose()
    }

    fn state_of(&self, p: &Paper, by_id: &HashMap<i64, &Paper>) -> Result<PaperState> {
        let mut record = self.record(p, by_id, true)?;
        record.pdf = p.pdf.clone().filter(|rel| self.root.join(rel).is_file());
        let text = format!("text/{}.md", p.key);
        record.text = self.root.join(&text).is_file().then_some(text);
        Ok(PaperState { record, status: Some(p.status), status_detail: p.status_detail.clone(), updated_at: p.updated_at, was: self.db.former_keys(p.id)?, files: self.paper_files(p)? })
    }

    /// A paper's files: its PDF, extracted text and figures.
    pub fn paper_files(&self, p: &Paper) -> Result<Vec<FileRef>> {
        let mut rels = Vec::new();
        if let Some(rel) = p.pdf.as_deref().filter(|rel| shareable(rel) && self.root.join(rel).is_file()) {
            rels.push(rel.to_string());
        }
        let text = format!("text/{}.md", p.key);
        if self.root.join(&text).is_file() {
            rels.push(text);
        }
        let figures = format!("figures/{}", p.key);
        if let Ok(entries) = std::fs::read_dir(self.root.join(&figures)) {
            let mut names: Vec<String> = entries.flatten().filter(|e| e.path().is_file()).filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| !n.starts_with('.')).collect();
            names.sort();
            rels.extend(names.into_iter().map(|n| format!("{figures}/{n}")));
        }
        rels.iter().map(|rel| file_ref(&self.root, rel)).collect()
    }

    fn feed_state(&self, query: &str) -> Result<Option<FeedState>> {
        let Some(f) = self.db.feed_by_query(query)? else { return Ok(None) };
        Ok(Some(FeedState { items: self.db.items_of_feed(f.id)?, query: f.query, sources: f.sources, checked_at: f.checked_at }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ops this Papyrus knows, all of them.
    fn apply_all(lib: &Library, queue: &Queue, ops: &[Op], ids: &[String]) -> Vec<Applied> {
        super::apply_all(lib, queue, &ops.iter().cloned().map(Some).collect::<Vec<_>>(), ids)
    }
    use crate::model::Summary;

    fn library() -> (tempfile_dir::Dir, Library) {
        let dir = tempfile_dir::Dir::new();
        let lib = Library::open(dir.path()).unwrap();
        (dir, lib)
    }

    /// A throwaway folder, removed when dropped.
    mod tempfile_dir {
        use std::path::{Path, PathBuf};
        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Dir {
                use std::sync::atomic::{AtomicU32, Ordering};
                static N: AtomicU32 = AtomicU32::new(0);
                let p = std::env::temp_dir().join(format!("papyrus-sync-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
                let _ = std::fs::remove_dir_all(&p);
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn ready(lib: &Library, key: &str) -> i64 {
        let p = Paper { key: key.into(), title: format!("Paper {key}"), status: Status::Ready, summary: Some(Summary { tldr: "A finding.".into(), ..Summary::default() }), ..Paper::default() };
        lib.db.insert(&p).unwrap()
    }

    #[test]
    fn ops_edit_papers_by_their_shared_ids() {
        let (_dir, lib) = library();
        let queue = Queue::new();
        ready(&lib, "li2013");
        let ops = vec![
            Op::Star { key: "li2013".into(), on: true },
            Op::AddTag { key: "li2013".into(), tag: "alignment".into() },
            Op::SetInCollection { key: "li2013".into(), collection: "Thesis".into(), inside: true },
            Op::AddHighlight { key: "li2013".into(), id: "h1".into(), page: 2, quote: "seed and extend".into(), comment: String::new(), created_at: 0 },
            Op::AddHighlight { key: "li2013".into(), id: "h1".into(), page: 2, quote: "seed and extend".into(), comment: String::new(), created_at: 0 },
            Op::SetHighlightComment { id: "h1".into(), comment: "the core idea".into() },
            Op::SetNotes { key: "li2013".into(), notes: "Read for chapter 2".into(), base: None },
            Op::Star { key: "gone2020".into(), on: true },
            Op::SetReadState { key: "li2013".into(), state: ReadState::Reading },
        ];
        let results = apply_all(&lib, &queue, &ops, &[]);
        assert!(results[..7].iter().all(|r| r.ok), "{results:?}");
        assert!(!results[7].ok && results[7].error.as_deref().unwrap().contains("gone2020"), "a stale op fails alone");
        assert!(results[8].ok, "and the ops after it still apply");

        let s = lib.paper_state("li2013").unwrap().unwrap();
        assert!(s.record.starred);
        assert_eq!(s.record.tags.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>(), ["alignment"]);
        assert_eq!(s.record.collections, ["Thesis"]);
        assert_eq!(s.record.highlights.len(), 1, "sending a highlight twice adds it once");
        assert_eq!((s.record.highlights[0].id.as_str(), s.record.highlights[0].comment.as_str()), ("h1", "the core idea"));
        assert_eq!(s.record.notes, "Read for chapter 2");
        assert_eq!(s.record.read_state, ReadState::Reading);
        assert_eq!(s.status, Some(Status::Ready));

        apply_all(&lib, &queue, &[Op::DeleteHighlight { id: "h1".into() }, Op::DeleteHighlight { id: "h1".into() }], &[]).iter().for_each(|r| assert!(r.ok));
        assert!(lib.paper_state("li2013").unwrap().unwrap().record.highlights.is_empty());
    }

    #[test]
    fn a_pull_gives_records_as_they_are_and_deletions() {
        let (_dir, lib) = library();
        let queue = Queue::new();
        ready(&lib, "a2020");
        ready(&lib, "b2021");
        std::fs::create_dir_all(lib.root.join("text")).unwrap();
        std::fs::write(lib.text_path("a2020"), "# A\nSome text").unwrap();

        let first = lib.changes(0, 100).unwrap();
        assert_eq!(first.changes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a2020", "b2021"]);
        let a = first.changes[0].paper.as_ref().unwrap();
        assert_eq!(a.record.summary.as_ref().unwrap().tldr, "A finding.");
        assert_eq!(a.files, [FileRef { path: "text/a2020.md".into(), hash: content_hash(b"# A\nSome text"), size: 13 }]);

        apply_all(&lib, &queue, &[Op::AddCollection { name: "Thesis".into() }, Op::RemovePaper { key: "b2021".into() }], &[]);
        let next = lib.changes(first.latest, 100).unwrap();
        let got: Vec<(&str, &str, bool)> = next.changes.iter().map(|c| (c.kind.as_str(), c.id.as_str(), c.deleted)).collect();
        assert_eq!(got, [("collection", "Thesis", false), ("paper", "b2021", true)]);
        assert!(lib.changes(next.latest, 100).unwrap().changes.is_empty(), "nothing new");

        let paged = lib.changes(0, 1).unwrap();
        assert!(paged.more && paged.changes.len() == 1);
        let rest = lib.changes(paged.latest, 100).unwrap();
        assert!(!rest.more && rest.changes.len() == 2, "a deleted paper comes once, as a deletion");
    }

    #[test]
    fn requests_go_to_the_queue() {
        let (_dir, lib) = library();
        let queue = Queue::new();
        let id = ready(&lib, "a2020");
        apply_all(&lib, &queue, &[Op::Reread { key: "a2020".into(), model: String::new(), effort: "high".into() }], &[]);
        assert_eq!(queue.view().place(id), Some(1));
        assert_eq!(queue.state().waiting[0], Job::Reread(id, "opus".into(), "high".into()), "the home base's model when none is named");
        assert_eq!(lib.db.paper(id).unwrap().status, Status::Queued);
        apply_all(&lib, &queue, &[Op::Pause { paused: true }, Op::Unqueue { keys: vec!["a2020".into()] }], &[]);
        assert!(queue.view().paused && queue.view().place(id).is_none());
        assert_eq!(lib.db.paper(id).unwrap().status, Status::Ready, "taken out, it goes back to how it was");
    }

    #[test]
    fn only_paper_files_are_shareable() {
        for ok in ["pdfs/li2013.pdf", "text/li2013.md", "figures/li2013/fig1.png"] {
            assert!(shareable(ok), "{ok}");
        }
        for bad in ["", ".papyrus/library.db", "pdfs/../.papyrus/library.db", "/etc/passwd", "pdfs/", "notes/li2013.md", "figures/li2013/.hidden", "pdfs/a\\b"] {
            assert!(!shareable(bad), "{bad}");
        }
    }

    #[test]
    fn a_full_disk_puts_edits_off_and_a_removed_paper_does_not() {
        let (_dir, lib) = library();
        lib.db.insert(&Paper { key: "a2020".into(), title: "A".into(), ..Paper::default() }).unwrap();
        let long = "an hour of thinking ".repeat(50_000);
        let ops = [
            Op::Star { key: "gone2020".into(), on: true },
            Op::SetNotes { key: "a2020".into(), notes: long.clone(), base: None },
            Op::SetNotes { key: "a2020".into(), notes: "shorter".into(), base: None },
        ];
        lib.db.limit_growth(Some(2));
        let r = apply_all(&lib, &Queue::new(), &ops, &[]);
        assert_eq!(r.iter().map(|r| (r.ok, r.later)).collect::<Vec<_>>(), [(false, false), (false, true), (false, true)], "{r:?}");
        lib.db.limit_growth(None);
        let r = apply_all(&lib, &Queue::new(), &ops[1..], &[]);
        assert!(r.iter().all(|r| r.ok), "{r:?}");
        assert_eq!(lib.db.find_by_key("a2020").unwrap().unwrap().user_notes, "shorter");
    }

    #[test]
    fn a_library_knows_when_it_went_back() {
        let (_dir, lib) = library();
        let add = |k: &str| lib.db.insert(&Paper { key: k.into(), title: k.into(), ..Paper::default() }).unwrap();
        add("a");
        let first = lib.begin_run().unwrap();
        add("b");
        let seen = lib.db.latest_change().unwrap();
        lib.db.compact_changes().unwrap();
        let second = lib.begin_run().unwrap();
        assert!(!lib.went_back(&first, seen).unwrap() && !lib.went_back(&second, seen).unwrap() && !lib.went_back("", seen).unwrap());
        add("c");
        assert!(!lib.went_back(&first, seen).unwrap());
        assert!(lib.went_back(&first, seen + 1).unwrap(), "that run ended before the change the device saw");
        assert!(lib.went_back("a run since lost", seen).unwrap());
        assert!(lib.went_back("", seen + 100).unwrap());
    }
}
