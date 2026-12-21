//! A device's side of a home base: talking to it, the outbox of edits waiting for it, and a
//! sync, which sends the outbox and then takes in every change since the last one.
//!
//! With a home base set, no device reads papers itself: adding a paper, reading it again and
//! the like go to the home base, through the outbox when it can't be reached. Edits (tags,
//! notes, highlights…) apply to the device's own copy at once and wait in the outbox too.

use crate::archive::LinkTo;
use crate::library::{Library, content_hash};
use crate::model::{Link, Reference, Status};
use crate::queue::Queue;
use crate::sync::{self, Applied, Change, Changes, FeedState, FileRef, Op, PROTOCOL, PaperState};
#[cfg(test)]
use crate::model::Paper;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

/// The port a home base listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 7420;
/// Ops sent in one request.
const BATCH: usize = 100;

/// The home base's URL from what the person typed in Settings: a Tailscale name (`homebase`),
/// `name:port`, or a whole `http://` URL.
pub fn url(setting: &str) -> Result<String> {
    let s = setting.trim().trim_end_matches('/');
    ensure!(!s.is_empty(), "No home base is set");
    if s.starts_with("http://") || s.starts_with("https://") {
        return Ok(s.to_string());
    }
    ensure!(!s.contains('/') && !s.contains(char::is_whitespace), "“{s}” is not a home base address: give its Tailscale name, like the name in `tailscale status`");
    let has_port = s.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    Ok(if has_port { format!("http://{s}") } else { format!("http://{s}:{DEFAULT_PORT}") })
}

/// A home base to talk to.
pub struct HomeBase {
    base: String,
    agent: ureq::Agent,
    files: ureq::Agent,
}

/// What a home base says of itself.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct BaseStatus {
    pub protocol: u32,
    pub version: String,
    pub library: String,
    pub reader: String,
    pub latest: i64,
    pub papers: usize,
}

impl HomeBase {
    /// The home base at `setting` (see [`url`]).
    pub fn new(setting: &str) -> Result<HomeBase> {
        let agent = |global: u64| -> ureq::Agent {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(10)))
                .timeout_global(Some(Duration::from_secs(global)))
                .build()
                .into()
        };
        Ok(HomeBase { base: url(setting)?, agent: agent(120), files: agent(1800) })
    }

    pub fn url(&self) -> &str {
        &self.base
    }

    fn unreachable(&self, e: ureq::Error) -> anyhow::Error {
        anyhow!("Couldn't reach the home base at {}: {e}. Is it on, and is Tailscale connected?", self.base)
    }

    fn answer<T: DeserializeOwned>(&self, r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<T> {
        let mut r = r.map_err(|e| self.unreachable(e))?;
        let status = r.status().as_u16();
        let v: Value = r.body_mut().with_config().limit(256 << 20).read_json().unwrap_or(Value::Null);
        if status != 200 {
            let msg = v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {status}"));
            bail!("The home base said: {msg}");
        }
        serde_json::from_value(v).context("reading the home base's answer")
    }

    pub fn status(&self) -> Result<BaseStatus> {
        let s: BaseStatus = self.answer(self.agent.get(format!("{}/v1/status", self.base)).call())?;
        ensure!(s.protocol == PROTOCOL, "The home base runs Papyrus {} (protocol {}), this device protocol {PROTOCOL}: update both to the same Papyrus", s.version, s.protocol);
        Ok(s)
    }

    pub fn changes(&self, since: i64) -> Result<Changes> {
        self.answer(self.agent.get(format!("{}/v1/changes?since={since}", self.base)).call())
    }

    pub fn push(&self, ops: &[Op]) -> Result<Vec<Applied>> {
        #[derive(serde::Deserialize)]
        struct Answer {
            results: Vec<Applied>,
        }
        let a: Answer = self.answer(self.agent.post(format!("{}/v1/ops", self.base)).send_json(json!({ "ops": ops })))?;
        ensure!(a.results.len() == ops.len(), "The home base answered {} of {} edits", a.results.len(), ops.len());
        Ok(a.results)
    }

    /// A file of the library, unless the copy here (`have`, its hash) is the same.
    pub fn file(&self, path: &str, have: Option<&str>) -> Result<Option<Vec<u8>>> {
        let mut req = self.files.get(format!("{}/v1/files/{path}", self.base));
        if let Some(h) = have {
            req = req.header("If-None-Match", format!("\"{h}\""));
        }
        let mut r = req.call().map_err(|e| self.unreachable(e))?;
        match r.status().as_u16() {
            304 => Ok(None),
            200 => {
                let mut bytes = Vec::new();
                r.body_mut().with_config().limit(1 << 30).reader().read_to_end(&mut bytes).context("receiving a file")?;
                Ok(Some(bytes))
            }
            s => bail!("The home base has no {path} (HTTP {s})"),
        }
    }

    /// Send a PDF: for the paper `key`, or as a new paper. Returns the paper's key.
    pub fn send_pdf(&self, key: Option<&str>, path: &Path) -> Result<String> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "paper.pdf".into());
        let req = match key {
            Some(k) => self.files.put(format!("{}/v1/pdfs/{k}", self.base)),
            None => self.files.post(format!("{}/v1/pdfs?name={}", self.base, encode(&name))),
        };
        let v: Value = self.answer(req.header("Content-Type", "application/pdf").send(&bytes[..]))?;
        v["key"].as_str().map(str::to_string).context("The home base did not say which paper it is")
    }

    /// Ask the library a question on the home base, waiting for the answer.
    pub fn ask(&self, question: &str) -> Result<String> {
        let v: Value = self.answer(self.agent.post(format!("{}/v1/ask", self.base)).send_json(json!({ "question": question })))?;
        self.wait_for(v["job"].as_u64().context("The home base started no job")?)
    }

    /// Compare papers on the home base, waiting for the comparison.
    pub fn compare(&self, keys: &[String], focus: &str) -> Result<String> {
        let v: Value = self.answer(self.agent.post(format!("{}/v1/compare", self.base)).send_json(json!({ "keys": keys, "focus": focus })))?;
        self.wait_for(v["job"].as_u64().context("The home base started no job")?)
    }

    fn wait_for(&self, job: u64) -> Result<String> {
        let started = Instant::now();
        loop {
            let v: Value = self.answer(self.agent.get(format!("{}/v1/jobs/{job}", self.base)).call())?;
            match v["state"].as_str() {
                Some("done") => return Ok(v["answer"].as_str().unwrap_or_default().to_string()),
                Some("failed") => bail!("{}", v["error"].as_str().unwrap_or("It failed")),
                _ if started.elapsed() > Duration::from_secs(45 * 60) => bail!("The home base is taking too long to answer"),
                _ => std::thread::sleep(Duration::from_secs(2)),
            }
        }
    }
}

/// `%`-encode a query value.
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// How a sync went.
#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    /// Edits the home base took.
    pub sent: usize,
    /// Edits it could not apply (their paper was removed elsewhere, say), with why.
    pub rejected: Vec<String>,
    /// Records taken in, and of them deletions.
    pub received: usize,
    pub deleted: usize,
    /// Files fetched, and their size.
    pub files: usize,
    pub bytes: u64,
    /// Papers here the home base doesn't have (found on a first sync; left alone).
    pub only_here: Vec<String>,
    /// Problems that did not stop the sync (a file that would not come).
    pub errors: Vec<String>,
}

impl SyncReport {
    /// "Sent 3 edits, received 12 changes, fetched 4 files (2.1 MB)".
    pub fn line(&self) -> String {
        let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut parts = vec![format!("sent {}", n(self.sent, "edit", "edits")), format!("received {}", n(self.received, "change", "changes"))];
        if self.files > 0 {
            parts.push(format!("fetched {} ({:.1} MB)", n(self.files, "file", "files"), self.bytes as f64 / 1e6));
        }
        if !self.rejected.is_empty() {
            parts.push(format!("{} not applied", n(self.rejected.len(), "edit", "edits")));
        }
        let mut s = parts.join(", ");
        if let Some(c) = s.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        s
    }
}

/// Whether an op is a request only the home base can carry out (it reads, or makes a paper
/// whose key the home base decides), rather than an edit the device makes to its copy too.
fn home_base_only(op: &Op) -> bool {
    matches!(op, Op::AddPaper { .. } | Op::Read { .. } | Op::Reread { .. } | Op::Stop { .. } | Op::Unqueue { .. } | Op::ReadNext { .. } | Op::Pause { .. })
}

impl Library {
    /// Whether this library syncs with a home base.
    pub fn has_home_base(&self) -> bool {
        !self.config.home_base.trim().is_empty()
    }

    /// Make an edit on a device: it applies to this copy at once (requests only the home base
    /// can carry out show as waiting) and goes in the outbox for the next sync.
    pub fn send(&self, op: Op) -> Result<()> {
        match &op {
            Op::Read { keys } => {
                for k in keys {
                    if let Some(p) = self.db.find_by_key(k)? {
                        self.db.set_status(p.id, Status::Queued, Some("Sent to the home base"))?;
                    }
                }
            }
            Op::Reread { key, .. } => {
                if let Some(p) = self.db.find_by_key(key)? {
                    self.db.set_status(p.id, Status::Queued, Some("Sent to the home base to read again"))?;
                }
            }
            op if !home_base_only(op) => {
                sync::apply(self, &Queue::default(), op)?;
            }
            _ => {}
        }
        self.db.outbox_push(&serde_json::to_string(&op)?)
    }

    /// Edits waiting for the home base.
    pub fn outbox(&self) -> Result<Vec<Op>> {
        Ok(self.db.outbox()?.into_iter().filter_map(|(_, json)| serde_json::from_str(&json).ok()).collect())
    }

    /// Send the outbox, then take in every change since the last sync, then fetch the files
    /// that changed. A home base that can't be reached leaves the outbox as it is.
    pub fn sync(&self, home: &HomeBase) -> Result<SyncReport> {
        let status = home.status()?;
        let mut report = SyncReport::default();

        // 1. The outbox, in order.
        let waiting = self.db.outbox()?;
        for chunk in waiting.chunks(BATCH) {
            let ops: Vec<Op> = chunk.iter().filter_map(|(_, json)| serde_json::from_str(json).ok()).collect();
            let results = home.push(&ops)?;
            for (op, r) in ops.iter().zip(&results) {
                if !r.ok {
                    report.rejected.push(format!("{}: {}", serde_json::to_string(op).unwrap_or_default(), r.error.clone().unwrap_or_default()));
                }
            }
            report.sent += results.iter().filter(|r| r.ok).count();
            self.db.outbox_sent(chunk.last().map_or(0, |(seq, _)| *seq))?;
        }

        // 2. Changes. A different library than last time starts from the beginning.
        let mut since: i64 = self.db.meta("since")?.and_then(|s| s.parse().ok()).unwrap_or(0);
        if self.db.meta("home_library")?.as_deref() != Some(status.library.as_str()) {
            since = 0;
        }
        let first = since == 0;
        let mut seen_keys: HashSet<String> = HashSet::new();
        let mut links: Vec<(String, Vec<LinkTo>)> = Vec::new();
        let mut files: Vec<(String, Vec<FileRef>)> = self.pending_files();
        loop {
            let page = home.changes(since)?;
            self.db.transaction(|| {
                for c in &page.changes {
                    if c.kind == "paper" && !c.deleted {
                        seen_keys.insert(c.id.clone());
                    }
                    self.receive(c, &mut links, &mut files)?;
                }
                Ok(())
            })?;
            report.received += page.changes.len();
            report.deleted += page.changes.iter().filter(|c| c.deleted).count();
            since = page.latest;
            self.db.set_meta("since", &since.to_string())?;
            self.db.set_meta("home_library", &status.library)?;
            self.save_pending_files(&files)?;
            if !page.more {
                break;
            }
        }
        self.receive_links(&links)?;
        if first {
            report.only_here = self.db.papers()?.into_iter().map(|p| p.key).filter(|k| !seen_keys.contains(k)).collect();
        }

        // 3. Files, once the records are in.
        let mut left = Vec::new();
        for (key, refs) in files {
            match self.fetch_files(home, &key, &refs, &mut report) {
                Ok(()) => {}
                Err(e) => {
                    report.errors.push(format!("{key}: {e:#}"));
                    left.push((key, refs));
                }
            }
        }
        self.save_pending_files(&left)?;
        Ok(report)
    }

    /// Files of papers whose last fetch didn't finish: tried again next sync.
    fn pending_files(&self) -> Vec<(String, Vec<FileRef>)> {
        self.db.meta("files_pending").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save_pending_files(&self, files: &[(String, Vec<FileRef>)]) -> Result<()> {
        self.db.set_meta("files_pending", &serde_json::to_string(files)?)
    }

    /// Take in one change from the home base.
    fn receive(&self, c: &Change, links: &mut Vec<(String, Vec<LinkTo>)>, files: &mut Vec<(String, Vec<FileRef>)>) -> Result<()> {
        match (c.kind.as_str(), c.deleted) {
            ("paper", true) => {
                files.retain(|(k, _)| *k != c.id);
                if let Some(p) = self.db.find_by_key(&c.id)? {
                    self.remove(p.id)?;
                }
            }
            ("paper", false) => {
                let s = c.paper.as_ref().context("a paper change without its paper")?;
                self.receive_paper(s)?;
                links.push((c.id.clone(), s.record.links.clone()));
                files.retain(|(k, _)| *k != c.id);
                files.push((c.id.clone(), s.files.clone()));
            }
            ("collection", true) => {
                if let Some(col) = self.db.collections()?.into_iter().find(|x| x.name == c.id) {
                    self.db.delete_collection(col.id)?;
                }
            }
            ("collection", false) => {
                self.db.create_collection(&c.id)?;
            }
            ("feed", true) => {
                if let Some(f) = self.db.feed_by_query(&c.id)? {
                    self.db.delete_feed(f.id)?;
                }
            }
            ("feed", false) => self.receive_feed(c.feed.as_ref().context("a topic change without its topic")?)?,
            _ => {}
        }
        Ok(())
    }

    /// A paper as the home base has it, written over the copy here.
    fn receive_paper(&self, s: &PaperState) -> Result<()> {
        let r = &s.record;
        ensure!(!r.key.trim().is_empty(), "a paper without a key");
        let existing = self.db.find_by_key(&r.key)?;
        let mut p = existing.clone().unwrap_or_default();
        p.key = r.key.clone();
        p.doi = r.doi.clone().filter(|d| !d.is_empty());
        p.title = r.title.clone();
        p.authors = r.authors.clone();
        p.year = r.year;
        p.venue = r.venue.clone();
        p.abstract_ = r.abstract_.clone();
        p.url = r.url.clone();
        p.source = r.source.clone();
        p.pdf = r.pdf.clone();
        p.summary = r.summary.clone();
        p.status = s.status.unwrap_or(if r.summary.is_some() { Status::Ready } else { Status::Unread });
        p.status_detail = s.status_detail.clone();
        let id = match &existing {
            Some(e) => {
                p.id = e.id;
                self.db.update(&p)?;
                e.id
            }
            None => {
                // A DOI held here by a paper under another key (added on this device before it
                // had a home base): the home base's copy wins.
                if let Some(d) = &p.doi
                    && let Some(other) = self.db.find_by_doi(d)?
                {
                    self.remove(other.id)?;
                }
                self.db.insert(&p)?
            }
        };
        if r.added_at > 0 {
            self.db.set_added_at(id, r.added_at)?;
        }
        self.db.set_starred(id, r.starred)?;
        self.db.set_read_state(id, r.read_state)?;
        self.db.set_user_notes(id, &r.notes)?;
        self.db.set_tags_exactly(id, &r.tags.iter().map(|t| (t.tag.clone(), t.by_claude)).collect::<Vec<_>>())?;
        // Collections: exactly those named.
        let have = self.db.collections_of(id)?;
        for name in r.collections.iter().filter(|n| !have.contains(n)) {
            let c = self.db.create_collection(name)?;
            self.db.set_in_collection(id, c, true)?;
        }
        for name in have.iter().filter(|n| !r.collections.contains(n)) {
            if let Some(c) = self.db.collections()?.into_iter().find(|c| &c.name == name) {
                self.db.set_in_collection(id, c.id, false)?;
            }
        }
        // Highlights, by their shared id.
        let marks: HashSet<&str> = r.highlights.iter().map(|h| h.id.as_str()).collect();
        for h in self.db.highlights_of(id)? {
            if !marks.contains(h.uid.as_str()) {
                self.db.delete_highlight(h.id)?;
            }
        }
        let here = self.db.highlights_of(id)?;
        for m in r.highlights.iter().filter(|m| !m.id.is_empty()) {
            match here.iter().find(|h| h.uid == m.id) {
                Some(h) if h.comment != m.comment.trim() => {
                    self.db.set_highlight_comment(h.id, &m.comment)?;
                }
                Some(_) => {}
                None => {
                    self.db.put_highlight(id, Some(&m.id), m.page, &m.quote, &m.comment, m.created_at)?;
                }
            }
        }
        self.db.set_summary_versions(id, &r.earlier_readings.iter().map(|e| (e.summary.clone(), e.created_at)).collect::<Vec<_>>())?;
        if let Some(refs) = &r.references {
            self.db.set_refs(id, &refs.iter().map(|x| Reference { doi: x.doi.clone(), text: x.text.clone(), in_library: None }).collect::<Vec<_>>())?;
        }
        if let Some(pdf) = s.files.iter().find(|f| Some(&f.path) == r.pdf.as_ref()) {
            self.db.set_pdf_hash(id, &pdf.hash)?;
        }
        Ok(())
    }

    /// Links between papers, once every paper of the sync is in.
    fn receive_links(&self, links: &[(String, Vec<LinkTo>)]) -> Result<()> {
        for (key, to) in links {
            let Some(src) = self.db.find_by_key(key)? else { continue };
            let mut resolved = Vec::new();
            for l in to {
                let dst = match self.db.find_by_key(&l.key)? {
                    Some(p) => Some(p),
                    None => l.doi.as_deref().map(|d| self.db.find_by_doi(d)).transpose()?.flatten(),
                };
                if let Some(dst) = dst {
                    resolved.push(Link { src: src.id, dst: dst.id, relation: l.relation.clone(), note: l.note.clone() });
                }
            }
            self.db.set_links_from(src.id, &resolved)?;
            self.write_note(&self.db.paper(src.id)?)?;
        }
        Ok(())
    }

    fn receive_feed(&self, f: &FeedState) -> Result<()> {
        let id = self.db.put_feed(&f.query, &f.sources, f.checked_at)?;
        for item in &f.items {
            let mut it = item.clone();
            it.feed_id = id;
            self.db.put_feed_item(&it)?;
        }
        Ok(())
    }

    /// Fetch a paper's files that are missing here or differ, and drop its figures that the
    /// home base no longer has.
    fn fetch_files(&self, home: &HomeBase, key: &str, refs: &[FileRef], report: &mut SyncReport) -> Result<()> {
        let Some(p) = self.db.find_by_key(key)? else { return Ok(()) };
        for f in refs.iter().filter(|f| sync::shareable(&f.path)) {
            let dst = self.root.join(&f.path);
            let have = dst.is_file().then(|| sync::file_ref(&self.root, &f.path).ok()).flatten().map(|r| r.hash);
            if have.as_deref() == Some(f.hash.as_str()) {
                continue;
            }
            let Some(bytes) = home.file(&f.path, have.as_deref())? else { continue };
            ensure!(content_hash(&bytes) == f.hash, "{} changed on the home base while it was fetched", f.path);
            if let Some(dir) = dst.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = dst.with_extension("part");
            std::fs::write(&tmp, &bytes).with_context(|| format!("saving {}", dst.display()))?;
            std::fs::rename(&tmp, &dst)?;
            report.files += 1;
            report.bytes += bytes.len() as u64;
        }
        let keep: HashSet<&str> = refs.iter().map(|f| f.path.as_str()).collect();
        if let Ok(entries) = std::fs::read_dir(self.figures_dir(&p.key)) {
            for e in entries.flatten() {
                let rel = format!("figures/{}/{}", p.key, e.file_name().to_string_lossy());
                if e.path().is_file() && !keep.contains(rel.as_str()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.write_note(&self.db.paper(p.id)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_base_addresses_become_urls() {
        assert_eq!(url("homebase").unwrap(), "http://homebase:7420");
        assert_eq!(url(" homebase:8000 ").unwrap(), "http://homebase:8000");
        assert_eq!(url("http://127.0.0.1:9000/").unwrap(), "http://127.0.0.1:9000");
        assert!(url("").is_err() && url("a b").is_err());
    }

    #[test]
    fn requests_wait_for_the_home_base_and_edits_apply_here_too() {
        let dir = std::env::temp_dir().join(format!("papyrus-device-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Library::open(&dir).unwrap();
        let id = lib.db.insert(&Paper { key: "a2020".into(), title: "A".into(), status: Status::Ready, ..Paper::default() }).unwrap();
        lib.send(Op::Star { key: "a2020".into(), on: true }).unwrap();
        lib.send(Op::AddPaper { input: "10.1000/xyz".into() }).unwrap();
        lib.send(Op::Reread { key: "a2020".into(), model: String::new(), effort: String::new() }).unwrap();
        let p = lib.db.paper(id).unwrap();
        assert!(p.starred, "an edit applies here at once");
        assert_eq!(p.status, Status::Queued, "a reading shows as waiting");
        assert_eq!(lib.db.papers().unwrap().len(), 1, "a paper to add waits for the home base, which picks its key");
        assert_eq!(lib.outbox().unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
