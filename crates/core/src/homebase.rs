//! A device's side of a home base: talking to it, the outbox of edits waiting for it, and a
//! sync, which sends the outbox and then takes in every change since the last one.
//!
//! With a home base set, no device reads papers itself: adding a paper, reading it again and
//! the like go to the home base, through the outbox when it can't be reached. Edits (tags,
//! notes, highlights…) apply to the device's own copy at once and wait in the outbox too, and
//! PDFs to add wait in `.papyrus/outgoing/`.
//!
//! The first sync with a home base joins the two libraries: the device's papers are merged into
//! the home base's (which adds and never overwrites), and from then on the device keeps its copy.
//!
//! [`follow`] is the loop an app runs to stay in step while it is open.

use crate::archive::LinkTo;
use crate::library::{Library, content_hash};
use crate::model::{Link, Reference, Status};
use crate::library::{Config, expand, modified};
use crate::model::{Paper, ReadState};
use crate::queue::{Queue, View, settle};
use crate::sync::{self, Applied, Change, Changes, FeedState, FileRef, Op, PROTOCOL, PaperState, QueueState};
use anyhow::{Context, Result, bail, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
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
    /// For the quick questions asked every few seconds, for syncing, and for files.
    news: ureq::Agent,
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
    /// Changes each time the home base starts: a device whose own library holds the same mark
    /// is looking at itself.
    pub serving: String,
    /// The library went back to an earlier state, a backup say, since this device last synced.
    pub went_back: bool,
    /// "Claude (opus, medium effort)", and its parts.
    pub reader: String,
    pub harness: String,
    pub model: String,
    pub effort: String,
    /// Whether it looks at the figures too.
    pub show_figures: bool,
    /// Its reader's settings can be changed from a device ([`HomeBase::set_reading`]).
    pub reading_settable: bool,
    /// What could read there. Empty from a home base too old to change it from a device.
    pub readers: Vec<ReaderThere>,
    pub latest: i64,
    pub papers: usize,
}

/// One of the programs that could read on a home base.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ReaderThere {
    pub harness: String,
    /// The model it would read with; empty for its own default.
    pub model: String,
    pub installed: bool,
}

/// How a home base reads, as a device may set it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Reading {
    /// What reads; empty leaves it as it is (devices from before this could be chosen).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub harness: String,
    pub model: String,
    pub effort: String,
    pub show_figures: bool,
}

impl Reading {
    /// What is wrong with it, if anything: it ends up on a command line.
    pub fn check(&self) -> Result<()> {
        ensure!(self.harness.is_empty() || crate::Harness::ALL.iter().any(|h| h.as_str() == self.harness), "“{}” is not a reader this home base knows", self.harness);
        let m = &self.model;
        let plain = m.len() <= 100 && !m.starts_with('-') && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._/:[]@*".contains(c));
        ensure!(plain, "“{m}” is not a model's name");
        ensure!(crate::EFFORTS.contains(&self.effort.as_str()), "“{}” is not a thinking level", self.effort);
        Ok(())
    }
}

/// What a paper is known by: enough to tell whether the home base has it, and its PDF.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PaperId {
    pub key: String,
    pub doi: Option<String>,
    /// [`content_hash`] of its PDF.
    pub pdf: Option<String>,
}

/// What the home base did with papers a device sent.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Taken {
    /// Each paper's key here, and the key the home base has it under.
    pub placed: BTreeMap<String, String>,
    pub errors: Vec<String>,
}

impl HomeBase {
    /// The home base at `setting` (see [`url`]).
    pub fn new(setting: &str) -> Result<HomeBase> {
        let agent = |global: u64| -> ureq::Agent {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(10)))
                .timeout_global(Some(Duration::from_secs(global)))
                // A phone's connections die while it sleeps; asking over one would hang.
                .max_idle_age(Duration::from_secs(5))
                .build()
                .into()
        };
        Ok(HomeBase { base: url(setting)?, news: agent(20), agent: agent(120), files: agent(1800) })
    }

    pub fn url(&self) -> &str {
        &self.base
    }

    fn unreachable(&self, e: ureq::Error) -> anyhow::Error {
        Unreachable(format!("Couldn't reach the home base at {}: {e}. Is it on, and is Tailscale connected?", self.base)).into()
    }

    fn answer<T: DeserializeOwned>(&self, r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<T> {
        let mut r = r.map_err(|e| self.unreachable(e))?;
        let status = r.status().as_u16();
        let v: Value = r.body_mut().with_config().limit(256 << 20).read_json().unwrap_or(Value::Null);
        if status != 200 {
            let msg = v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {status}"));
            // A 4xx says the request itself is wrong; anything else may pass.
            if (400..500).contains(&status) {
                return Err(Refused(msg).into());
            }
            bail!("The home base said: {msg}");
        }
        serde_json::from_value(v).context("reading the home base's answer")
    }

    /// What the home base says to a device that synced with it up to change `since`, in its `run`.
    fn status(&self, run: &str, since: i64) -> Result<BaseStatus> {
        let s: BaseStatus = self.answer(self.news.get(format!("{}/v1/status?since={since}&run={}", self.base, encode(run))).call())?;
        ensure!(s.protocol == PROTOCOL, "The home base runs Papyrus {} (protocol {}), this device protocol {PROTOCOL}: update both to the same Papyrus", s.version, s.protocol);
        Ok(s)
    }

    pub fn queue(&self) -> Result<QueueState> {
        self.answer(self.news.get(format!("{}/v1/queue", self.base)).call())
    }

    /// Change how the home base reads, from the next paper on.
    pub fn set_reading(&self, r: &Reading) -> Result<()> {
        let _: Value = self.answer(self.news.put(format!("{}/v1/reading", self.base)).send_json(r))?;
        Ok(())
    }

    /// Every paper the home base has.
    pub fn papers(&self) -> Result<Vec<PaperId>> {
        self.answer(self.agent.get(format!("{}/v1/papers", self.base)).call())
    }

    /// Merge the papers of a `.papyrus` export into the home base's library.
    pub fn send_papers(&self, export: &Path) -> Result<Taken> {
        let file = std::fs::File::open(export).with_context(|| format!("reading {}", export.display()))?;
        // A whole library can take long to send: no limit on the time it takes in all.
        let req = self.files.post(format!("{}/v1/import", self.base)).config().timeout_global(None).build();
        self.answer(req.header("Content-Type", "application/octet-stream").send(file))
    }

    pub fn changes(&self, since: i64) -> Result<Changes> {
        self.answer(self.agent.get(format!("{}/v1/changes?since={since}", self.base)).call())
    }

    /// Send edits, each with an id of its own: sent again under the same id, it is not made twice.
    /// They go as they are kept, those of a newer Papyrus that this one can't read too.
    pub fn push(&self, ops: &[Value], ids: &[String]) -> Result<Vec<Applied>> {
        #[derive(serde::Deserialize)]
        struct Answer {
            results: Vec<Applied>,
        }
        let a: Answer = self.answer(self.agent.post(format!("{}/v1/ops", self.base)).send_json(json!({ "ops": ops, "ids": ids })))?;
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

    /// Every file of its library that is backed up.
    pub(crate) fn stored_files(&self) -> Result<Vec<crate::backup::Stored>> {
        self.answer(self.agent.get(format!("{}/v1/backup", self.base)).call())
    }

    /// Save what it answers to `path` as a new file at `to`. Returns false if it has no such thing.
    pub(crate) fn download(&self, path: &str, to: &Path) -> Result<bool> {
        let mut r = self.files.get(format!("{}{path}", self.base)).call().map_err(|e| self.unreachable(e))?;
        match r.status().as_u16() {
            200 => {
                let mut file = std::fs::File::create(to).with_context(|| format!("creating {}", to.display()))?;
                std::io::copy(&mut r.body_mut().with_config().limit(1 << 36).reader(), &mut file).with_context(|| format!("saving {}", to.display()))?;
                Ok(true)
            }
            404 => Ok(false),
            s => bail!("The home base answered {path} with HTTP {s}"),
        }
    }

    /// Send a PDF: for the paper `key`, or as a new paper. Returns the paper's key. Sent again
    /// under the same `id`, it is not read twice.
    pub fn send_pdf(&self, key: Option<&str>, path: &Path, id: &str) -> Result<String> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "paper.pdf".into());
        let req = match key {
            Some(k) => self.files.put(format!("{}/v1/pdfs/{k}?id={}", self.base, encode(id))),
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
pub(crate) fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// How a sync went.
#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    /// Edits the home base took.
    pub sent: usize,
    /// Notes that had been changed at the same place elsewhere, and now hold both versions.
    pub kept_both: Vec<String>,
    /// Edits it could not apply (their paper was removed elsewhere, say), with why.
    pub rejected: Vec<String>,
    /// Records taken in, and of them deletions.
    pub received: usize,
    pub deleted: usize,
    /// Files fetched, and their size.
    pub files: usize,
    pub bytes: u64,
    /// The home base had gone back to a backup, and this device joined it again.
    pub went_back: bool,
    /// Papers of this device's own that were merged into the home base's library.
    pub joined: usize,
    /// Papers added at this device's request: (what was asked for, the paper here if it has
    /// arrived, whether it was in the library already).
    pub added: Vec<(String, Option<i64>, bool)>,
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
        if self.joined > 0 {
            parts.push(format!("added {} of this device's to the home base", n(self.joined, "paper", "papers")));
        }
        if self.went_back {
            parts.push("joined the home base again, which had gone back to an earlier state".into());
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

/// How long papers the home base couldn't take wait before they are sent again, in seconds.
const PAPERS_AGAIN: i64 = 600;

/// What a paper sent to be read says until the home base says otherwise.
const SENT: &str = "Sent to the home base";

/// The home base did not answer.
#[derive(Debug)]
struct Unreachable(String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreachable {}

/// Whether what went wrong is that the home base did not answer: what was to be sent waits.
pub fn is_unreachable(e: &anyhow::Error) -> bool {
    e.is::<Unreachable>()
}

/// The home base answered, and the answer was no: trying again won't help.
#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The home base said: {}", self.0)
    }
}

impl std::error::Error for Refused {}

/// A PDF waiting to be sent, in a folder of its own.
struct Outgoing {
    dir: PathBuf,
    pdf: PathBuf,
    /// The paper it is for; a new one if none.
    key: Option<String>,
}

impl Outgoing {
    /// What the home base knows this sending by.
    fn id(&self) -> String {
        self.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn name(&self) -> String {
        self.pdf.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn line(&self) -> String {
        match &self.key {
            Some(k) => format!("PDF for {k}: {}", self.name()),
            None => format!("Add {}", self.name()),
        }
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
        self.show_here(&op)?;
        self.db.outbox_push(&serde_json::to_string(&op)?)
    }

    /// Apply an op to this copy, as far as a device can.
    fn show_here(&self, op: &Op) -> Result<()> {
        let sent = |key: &str, line: &str| -> Result<()> {
            if let Some(p) = self.db.find_by_any_key(key)? {
                self.db.set_status(p.id, Status::Queued, Some(line))?;
            }
            Ok(())
        };
        match op {
            Op::Read { keys } => keys.iter().try_for_each(|k| sent(k, SENT)),
            Op::Reread { key, .. } => sent(key, SENT),
            op if home_base_only(op) => Ok(()),
            op => sync::apply(self, &Queue::default(), op).map(|_| ()),
        }
    }

    /// Edits waiting for the home base.
    pub fn outbox(&self) -> Result<Vec<Op>> {
        Ok(self.db.outbox()?.into_iter().filter_map(|(_, json)| serde_json::from_str(&json).ok()).collect())
    }

    /// Everything waiting for the home base, in words.
    pub fn waiting_for_home(&self) -> Result<Vec<String>> {
        let mut v: Vec<String> = self.outgoing().iter().map(Outgoing::line).collect();
        v.extend(self.outbox()?.iter().map(Op::line));
        let papers = self.papers_to_send()?.len();
        if papers > 0 {
            v.push(format!("Add {papers} imported paper{}", if papers == 1 { "" } else { "s" }));
        }
        Ok(v)
    }

    /// The new papers waiting to be sent: a PDF's file name, or the DOI or link typed.
    pub fn adding(&self) -> Result<Vec<String>> {
        let mut v: Vec<String> = self.outgoing().iter().filter(|o| o.key.is_none()).map(Outgoing::name).collect();
        v.extend(self.outbox()?.into_iter().filter_map(|op| if let Op::AddPaper { input } = op { Some(input) } else { None }));
        Ok(v)
    }

    /// Where PDFs wait to be sent.
    fn outgoing_dir(&self) -> PathBuf {
        self.root.join(".papyrus").join("outgoing")
    }

    /// Send a PDF to the home base at the next sync: for the paper `key`, or as a new paper. A
    /// copy waits in the library until then, so `path` may go.
    pub fn send_pdf(&self, key: Option<&str>, path: &Path) -> Result<()> {
        let mut head = [0u8; 5];
        std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).with_context(|| format!("reading {}", path.display()))?;
        ensure!(&head == b"%PDF-", "{} is not a PDF", path.display());
        let name = path.file_name().map_or_else(|| "paper.pdf".into(), |n| n.to_string_lossy().into_owned());
        // Named by when it was sent, so they go in order, and an id. Hidden until it is complete.
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let named = format!("{at:024}-{}", self.db.new_uid()?);
        let part = self.outgoing_dir().join(format!(".{named}"));
        std::fs::create_dir_all(&part)?;
        std::fs::copy(path, part.join(&name)).with_context(|| format!("copying {}", path.display()))?;
        if let Some(k) = key {
            std::fs::write(part.join("key"), k)?;
            if let Some(p) = self.db.find_by_any_key(k)? {
                self.db.set_status(p.id, Status::Queued, Some(SENT))?;
            }
        }
        std::fs::rename(&part, self.outgoing_dir().join(named))?;
        Ok(())
    }

    /// Move a PDF the home base refused to the inbox, for the person to deal with. It is not
    /// taken in from there again.
    fn keep_in_inbox(&self, pdf: &Path) -> Result<()> {
        let stem = pdf.file_stem().map_or_else(|| "paper".into(), |s| s.to_string_lossy().into_owned());
        let mut to = self.inbox().join(format!("{stem}.pdf"));
        for n in 2.. {
            if !to.exists() {
                break;
            }
            to = self.inbox().join(format!("{stem} {n}.pdf"));
        }
        let md = std::fs::metadata(pdf)?;
        self.db.mark_watch_seen(&to.display().to_string(), md.len(), modified(&md))?;
        std::fs::rename(pdf, &to).with_context(|| format!("moving {} to the inbox", pdf.display()))
    }

    /// PDFs waiting to be sent, in the order they came.
    fn outgoing(&self) -> Vec<Outgoing> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(self.outgoing_dir()).into_iter().flatten().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
        dirs.sort();
        dirs.into_iter()
            .filter_map(|dir| {
                let pdf = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n != "key"))?;
                Some(Outgoing { key: std::fs::read_to_string(dir.join("key")).ok(), pdf, dir })
            })
            .collect()
    }

    /// Send every PDF of a folder that was not taken in before (see
    /// [`Library::import_folder`]) to the home base. Returns how many, and what went wrong.
    pub fn send_folder(&self, dir: &Path, consume: bool) -> Result<(usize, Vec<String>)> {
        let mut n = 0;
        let errors = self.take_in(dir, |path| {
            self.send_pdf(None, path)?;
            n += 1;
            if consume {
                let _ = std::fs::remove_file(path);
            }
            Ok(())
        })?;
        Ok((n, errors))
    }

    /// Have papers imported on this device merged into the home base's library at the next sync.
    pub fn send_papers(&self, ids: &[i64]) -> Result<()> {
        let mut keys = self.papers_to_send()?;
        for id in ids {
            let key = self.db.paper(*id)?.key;
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        self.db.set_meta("papers_retry_at", "0")?;
        self.db.set_meta("papers_to_send", &serde_json::to_string(&keys)?)
    }

    /// Whether papers of this device's are to be sent now: ones the home base couldn't take wait
    /// a while, since they go whole.
    fn papers_due(&self) -> Result<bool> {
        let at = self.db.meta("papers_retry_at")?.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        Ok(at <= crate::db::now() && !self.papers_to_send()?.is_empty())
    }

    fn papers_to_send(&self) -> Result<Vec<String>> {
        Ok(self.db.meta("papers_to_send")?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    /// The edits in the outbox that the home base's Papyrus was too old for. They wait for it to be
    /// updated, and so for another `run` of it.
    fn held(&self, run: &str) -> Result<HashSet<i64>> {
        let kept: Option<(String, HashSet<i64>)> = self.db.meta("edits_held")?.and_then(|s| serde_json::from_str(&s).ok());
        Ok(kept.filter(|(in_run, _)| in_run == run).map(|(_, held)| held).unwrap_or_default())
    }

    /// Whether anything here waits for the home base and can be sent to it now.
    pub fn has_waiting(&self) -> Result<bool> {
        let held = self.held(&self.db.meta("run")?.unwrap_or_default())?;
        Ok(self.db.outbox()?.iter().any(|(seq, _)| !held.contains(seq)) || !self.outgoing().is_empty() || self.papers_due()? || !self.pending_files().is_empty())
    }

    /// Stand alone again. Papers waiting for the home base to read them go back as they were, and
    /// what was to be added there is added here. Returns the papers now to be read, and what
    /// could not be added. Edits are in this copy already. Joining a home base later starts anew.
    pub fn leave_home_base(&self) -> Result<(Vec<i64>, Vec<String>)> {
        for p in self.db.papers()?.iter().filter(|p| p.status.busy()) {
            settle(self, p.id);
        }
        self.db.set_meta("home_library", "")?;
        self.db.set_meta("papers_to_send", "[]")?;
        let (mut read, mut errors) = (Vec::new(), Vec::new());
        for o in self.outgoing() {
            let r = (|| {
                if let Some(p) = o.key.as_deref().map(|k| self.db.find_by_any_key(k)).transpose()?.flatten() {
                    self.attach_pdf(p.id, &o.pdf)?;
                    return Ok(Some(p.id));
                }
                let (id, here) = self.add(&o.pdf.to_string_lossy())?;
                match self.not_kept(id, &o.pdf)? {
                    Some(why) => bail!(why),
                    None => Ok((!here).then_some(id)),
                }
            })();
            match r {
                Ok(id) => read.extend(id),
                Err(e) => {
                    errors.push(format!("{}: {e:#}", o.name()));
                    self.keep_in_inbox(&o.pdf)?;
                }
            }
            std::fs::remove_dir_all(&o.dir).with_context(|| format!("removing {}", o.dir.display()))?;
        }
        for (seq, json) in self.db.outbox()? {
            if let Ok(Op::AddPaper { input }) = serde_json::from_str(&json) {
                match self.add(&input) {
                    Ok((id, here)) => read.extend((!here).then_some(id)),
                    Err(e) => errors.push(format!("{input}: {e:#}")),
                }
            }
            self.db.outbox_replace(seq, None)?;
        }
        Ok((read, errors))
    }

    /// The home base's status, as it concerns this device.
    pub fn status_of(&self, home: &HomeBase) -> Result<BaseStatus> {
        let since = self.db.meta("since")?.and_then(|s| s.parse().ok()).unwrap_or(0);
        let run = self.db.meta("run")?.unwrap_or_default();
        let status = home.status(&run, since)?;
        // Nothing was lost up to here, so the same goes for the run it is in now.
        if !status.went_back && run != status.serving && self.joined(&status)? {
            self.db.set_meta("run", &status.serving)?;
        }
        Ok(status)
    }

    /// Whether this device has joined the library this home base serves.
    fn joined(&self, status: &BaseStatus) -> Result<bool> {
        Ok(self.db.meta("home_library")?.as_deref() == Some(status.library.as_str()))
    }

    /// Send what waits, then take in every change since the last sync, then fetch the files
    /// that changed. What a home base that can't be reached was to get goes on waiting.
    pub fn sync(&self, home: &HomeBase) -> Result<SyncReport> {
        // Asked for: papers it couldn't take before are tried at once.
        self.db.set_meta("papers_retry_at", "0")?;
        let report = self.sync_waiting(home)?;
        self.db.set_meta("synced_at", &crate::db::now().to_string())?;
        Ok(report)
    }

    /// A sync that leaves papers the home base couldn't take until their time comes.
    pub fn sync_waiting(&self, home: &HomeBase) -> Result<SyncReport> {
        let status = self.status_of(home)?;
        self.sync_with(home, &status)
    }

    fn sync_with(&self, home: &HomeBase, status: &BaseStatus) -> Result<SyncReport> {
        ensure!(
            status.serving.is_empty() || self.db.meta("serving")?.as_deref() != Some(status.serving.as_str()),
            "This is the home base's own library. A device needs a library folder of its own"
        );
        let mut report = SyncReport::default();

        // 1. Papers of this device's own: all of them on the first sync with this home base,
        // then those imported here since. Of a home base that went back to a backup, this device
        // may have what it lost: they join again.
        let joined = self.joined(status)?;
        report.went_back = joined && status.went_back;
        let first = !joined || report.went_back;
        let own: Vec<Paper> = if first {
            self.db.papers()?
        } else if self.papers_due()? {
            let keys = self.papers_to_send()?;
            keys.iter().filter_map(|k| self.db.find_by_any_key(k).transpose()).collect::<Result<_>>()?
        } else {
            Vec::new()
        };
        if !own.is_empty() {
            let (renamed, left) = self.merge_into(home, &own, &mut report)?;
            self.readdress(&renamed, !joined)?;
            if !left.is_empty() {
                self.db.set_meta("papers_retry_at", &(crate::db::now() + PAPERS_AGAIN).to_string())?;
            }
            self.db.set_meta("papers_to_send", &serde_json::to_string(&left)?)?;
        } else if !joined {
            self.readdress(&HashMap::new(), true)?;
        }
        if first {
            self.db.transaction(|| {
                self.db.set_meta("since", "0")?;
                self.db.set_meta("run", "")?;
                self.db.set_meta("home_library", &status.library)
            })?;
        }

        // 2. PDFs. One the home base won't take is reported, and goes (back) to the inbox if it
        // was to be a new paper; one it couldn't take this time (its disk is full, say) stays,
        // and holds up nothing else.
        let mut asked: Vec<(String, String, bool)> = Vec::new();
        let unsent: HashSet<String> = self.papers_to_send()?.into_iter().collect();
        for o in self.outgoing() {
            // Its paper goes first.
            if o.key.as_ref().is_some_and(|k| unsent.contains(k)) {
                continue;
            }
            match home.send_pdf(o.key.as_deref(), &o.pdf, &o.id()) {
                Ok(key) => {
                    report.sent += 1;
                    if o.key.is_none() {
                        let here = self.db.find_by_any_key(&key)?.is_some();
                        asked.push((o.name(), key, here));
                    }
                }
                Err(e) if e.is::<Refused>() => {
                    report.rejected.push(format!("{}: {e:#}", o.line()));
                    self.keep_in_inbox(&o.pdf)?;
                    if let Some(p) = o.key.as_deref().map(|k| self.db.find_by_any_key(k)).transpose()?.flatten() {
                        self.unsend(&p);
                    }
                }
                Err(e) if e.is::<Unreachable>() => return Err(e),
                Err(e) => {
                    report.errors.push(format!("{}: {e:#}", o.line()));
                    continue;
                }
            }
            std::fs::remove_dir_all(&o.dir).with_context(|| format!("removing {}", o.dir.display()))?;
        }

        // 3. The outbox, in order. At an edit it couldn't make this time, the rest waits too. A
        // paper still to be sent takes its edits with it: the home base doesn't know it.
        if !unsent.is_empty() {
            for (seq, json) in self.db.outbox()? {
                let Ok(op) = serde_json::from_str::<Op>(&json) else { continue };
                let mut rest = op.clone();
                if !rest.map_keys(&mut |k| (!unsent.contains(k)).then(|| k.to_string())) {
                    self.db.outbox_replace(seq, None)?;
                } else if rest != op {
                    self.db.outbox_replace(seq, Some(&serde_json::to_string(&rest)?))?;
                }
            }
            for k in &unsent {
                self.db.find_by_key(k)?.iter().for_each(|p| self.unsend(p));
            }
        }
        let mut held = self.held(&status.serving)?;
        let waiting: Vec<(i64, String)> = self.db.outbox()?.into_iter().filter(|(seq, _)| !held.contains(seq)).collect();
        let ids = self.db.outbox_ids()?;
        'outbox: for chunk in waiting.chunks(BATCH) {
            let ops: Vec<Value> = chunk.iter().map(|(_, json)| serde_json::from_str(json).unwrap_or_default()).collect();
            let named: Vec<String> = chunk.iter().map(|(seq, _)| ids.get(seq).cloned().unwrap_or_default()).collect();
            let results = home.push(&ops, &named)?;
            ensure!(results.len() == ops.len(), "The home base answered {} of {} edits", results.len(), ops.len());
            for ((seq, json), r) in chunk.iter().zip(&results) {
                let op: Option<Op> = serde_json::from_str(json).ok();
                let line = op.as_ref().map_or_else(|| "An edit made in a newer Papyrus".into(), Op::line);
                if r.later {
                    report.errors.push(format!("{line}: {}. It is sent again later", r.error.clone().unwrap_or_default()));
                    break 'outbox;
                }
                if r.unknown {
                    report.errors.push(format!("{line}: {}. It waits here until then", r.error.clone().unwrap_or_default()));
                    held.insert(*seq);
                    self.db.set_meta("edits_held", &serde_json::to_string(&(&status.serving, &held))?)?;
                    continue;
                }
                self.db.outbox_replace(*seq, None)?;
                report.sent += r.ok as usize;
                if r.kept_both {
                    report.kept_both.push(format!("{line} were changed on two devices at the same place: both versions are in them"));
                }
                if !r.ok {
                    report.rejected.push(format!("{line}: {}", r.error.clone().unwrap_or_default()));
                    if let Some(Op::Read { keys }) = &op {
                        for k in keys {
                            self.db.find_by_any_key(k)?.iter().for_each(|p| self.unsend(p));
                        }
                    }
                    if let Some(Op::Reread { key, .. }) = &op {
                        self.db.find_by_any_key(key)?.iter().for_each(|p| self.unsend(p));
                    }
                } else if let (Some(Op::AddPaper { input }), Some(key)) = (&op, &r.key) {
                    let here = self.db.find_by_any_key(key)?.is_some();
                    asked.push((input.clone(), key.clone(), here));
                }
            }
        }

        // 4. Changes.
        let mut since: i64 = self.db.meta("since")?.and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut links: Vec<(String, Vec<LinkTo>)> = Vec::new();
        let mut came: HashSet<String> = HashSet::new();
        let mut files: Vec<(String, Vec<FileRef>)> = self.pending_files();
        loop {
            let page = home.changes(since)?;
            let unsent = self.make_way(&page.changes)?;
            self.db.transaction(|| {
                self.receive_new_keys(&page.changes)?;
                for c in page.changes.iter().filter(|c| !(c.deleted && c.kind == "paper" && unsent.contains(&c.id))) {
                    self.receive(c, &mut links, &mut files)?;
                }
                Ok(())
            })?;
            report.received += page.changes.len();
            came.extend(page.changes.iter().filter(|c| c.paper.is_some()).map(|c| c.id.clone()));
            report.deleted += page.changes.iter().filter(|c| c.deleted).count();
            since = page.latest;
            self.db.transaction(|| {
                self.db.set_meta("since", &since.to_string())?;
                self.db.set_meta("run", &page.run)
            })?;
            self.save_pending_files(&files)?;
            if !page.more {
                break;
            }
        }
        self.receive_links(&links)?;
        // Edits made here while the changes came in were written over: they show again, and go
        // to the home base next time.
        if report.received > 0 {
            for op in self.outbox()? {
                // Notes are merged into what came; into notes that are still this device's own,
                // an edit they hold already would come twice.
                if let Op::SetNotes { key, .. } = &op
                    && !self.db.find_by_any_key(key)?.is_some_and(|p| came.contains(&p.key))
                {
                    continue;
                }
                let _ = self.show_here(&op);
            }
        }
        for (input, key, here) in asked {
            report.added.push((input, self.db.find_by_any_key(&key)?.map(|p| p.id), here));
        }

        // 5. Files, once the records are in.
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
        if report.files > 0 {
            self.trim_files(KEPT, None)?;
        }
        Ok(report)
    }

    /// Put a paper whose request the home base refused back as it was.
    fn unsend(&self, p: &Paper) {
        if p.status == Status::Queued && p.status_detail.as_deref() == Some(SENT) {
            settle(self, p.id);
        }
    }

    /// Point what waits to be sent at the keys its papers have now: `renamed`, or those they were
    /// given earlier. A device `joining` a home base knows none of its papers, so what waits for
    /// a paper no longer here (its removal, say) goes: it would hit another of the same key.
    fn readdress(&self, renamed: &HashMap<String, String>, joining: bool) -> Result<()> {
        let key_now = |k: &str| -> Result<Option<String>> {
            Ok(match renamed.get(k) {
                Some(new) => Some(new.clone()),
                None => self.db.find_by_any_key(k)?.map(|p| p.key).or_else(|| (!joining).then(|| k.to_string())),
            })
        };
        self.db.transaction(|| {
            for (seq, json) in self.db.outbox()? {
                let Ok(op) = serde_json::from_str::<Op>(&json) else { continue };
                let mut now = op.clone();
                let mut failed = None;
                let left = now.map_keys(&mut |k| key_now(k).unwrap_or_else(|e| { failed = Some(e); None }));
                if let Some(e) = failed {
                    return Err(e);
                }
                if !left {
                    self.db.outbox_replace(seq, None)?;
                } else if now != op {
                    self.db.outbox_replace(seq, Some(&serde_json::to_string(&now)?))?;
                }
            }
            Ok(())
        })?;
        for o in self.outgoing() {
            let Some(k) = &o.key else { continue };
            match key_now(k)? {
                Some(now) if now == *k => {}
                Some(now) => std::fs::write(o.dir.join("key"), now)?,
                None => std::fs::remove_dir_all(&o.dir)?,
            }
        }
        Ok(())
    }

    /// Papers of this device's own that are still to be sent make way for the home base's of the
    /// same key or DOI, rather than being written over. Returns their keys.
    fn make_way(&self, changes: &[Change]) -> Result<HashSet<String>> {
        let mut unsent = self.papers_to_send()?;
        let mut renamed = HashMap::new();
        if unsent.is_empty() {
            return Ok(HashSet::new());
        }
        for s in changes.iter().filter_map(|c| c.paper.as_ref()) {
            for k in std::iter::once(&s.record.key).chain(&s.was) {
                let Some(at) = unsent.iter().position(|u| u == k) else { continue };
                let Some(mut p) = self.db.find_by_key(k)? else { continue };
                let new = self.unique_key(&format!("{k}-here"), None)?;
                self.change_key(&mut p, new.clone())?;
                self.write_note(&p)?;
                renamed.insert(k.clone(), new.clone());
                unsent[at] = new;
                self.db.set_meta("papers_to_send", &serde_json::to_string(&unsent)?)?;
            }
            if let Some(d) = s.record.doi.as_deref().filter(|d| !d.is_empty())
                && let Some(p) = self.db.find_by_doi(d)?.filter(|p| unsent.contains(&p.key))
            {
                self.db.update(&Paper { doi: None, ..p })?;
            }
        }
        if !renamed.is_empty() {
            self.readdress(&renamed, false)?;
        }
        Ok(unsent.into_iter().collect())
    }

    /// Merge papers of this device's into the home base's library, and take the keys it has
    /// them under. Returns the new keys by the old, and the papers it couldn't take, by their
    /// key here.
    fn merge_into(&self, home: &HomeBase, own: &[Paper], report: &mut SyncReport) -> Result<(HashMap<String, String>, Vec<String>)> {
        let theirs = home.papers()?;
        self.backfill_hashes()?;
        let here = self.db.paper_ids()?;
        // The home base finds a paper it has by DOI; then its PDF need not travel.
        let has_pdf = |p: &Paper| {
            here.iter().find(|h| h.key == p.key).is_some_and(|h| h.doi.is_some() && h.pdf.is_some() && theirs.iter().any(|t| t.doi == h.doi && t.pdf == h.pdf))
        };
        let file = self.root.join(".papyrus").join(format!("to-home-base-{}.papyrus", std::process::id()));
        let ids: Vec<i64> = own.iter().map(|p| p.id).collect();
        let sent = self.export_archive_with(Some(&ids), &file, true, &|p| !has_pdf(p)).and_then(|_| home.send_papers(&file));
        let _ = std::fs::remove_file(&file);
        let taken = sent?;
        report.joined = taken.placed.len();
        report.errors.extend(taken.errors.into_iter().map(|e| format!("{e}. It stays on this device, and is sent again later")));
        let mut renamed = HashMap::new();
        let mut left = Vec::new();

        // Out of the way first, then to their new keys: two papers may swap theirs.
        let mut moving: Vec<(Paper, String)> = Vec::new();
        for p in own {
            let to = match taken.placed.get(&p.key) {
                Some(k) if *k == p.key => continue,
                Some(k) => k.clone(),
                // Not taken: it must not be mistaken for the home base's paper of that key.
                None if theirs.iter().any(|t| t.key == p.key) => format!("{}-here", p.key),
                None => {
                    left.push(p.key.clone());
                    continue;
                }
            };
            if !taken.placed.contains_key(&p.key) {
                left.push(to.clone());
            }
            renamed.insert(p.key.clone(), to.clone());
            let mut p = p.clone();
            let aside = self.unique_key("moving", None)?;
            self.change_key(&mut p, aside)?;
            moving.push((p, to));
        }
        let known = self.papers_to_send()?;
        let joined = self.db.meta("home_library")?.is_some_and(|l| !l.is_empty());
        for (mut p, to) in moving {
            if let Some(mut other) = self.db.find_by_key(&to)? {
                let mine = own.iter().find(|o| o.id == other.id);
                let merged = mine.is_some_and(|o| taken.placed.get(&o.key) == Some(&to));
                if merged || mine.is_none() && joined && !known.contains(&other.key) {
                    // This device's copy of the same paper: the home base has all of it.
                    self.db.set_home_files(p.id, &self.db.home_files(other.id)?)?;
                    self.remove(other.id)?;
                } else {
                    let aside = self.unique_key(&format!("{to}-here"), None)?;
                    self.change_key(&mut other, aside.clone())?;
                    left.retain(|k| *k != to);
                    left.push(aside.clone());
                    renamed.insert(mine.map_or_else(|| to.clone(), |o| o.key.clone()), aside);
                }
            }
            self.change_key(&mut p, to)?;
            self.write_note(&self.db.paper(p.id)?)?;
        }
        Ok((renamed, left))
    }

    /// Papers whose key changed on the home base keep their place here: the copy under the old
    /// key becomes the one under the new, rather than going and coming back.
    fn receive_new_keys(&self, changes: &[Change]) -> Result<()> {
        for (key, s) in changes.iter().filter_map(|c| Some((&c.id, c.paper.as_ref()?))) {
            if s.was.is_empty() || self.db.key_taken(key)? {
                continue;
            }
            for old in &s.was {
                if let Some(mut p) = self.db.find_by_key(old)? {
                    self.change_key(&mut p, key.clone())?;
                    break;
                }
            }
        }
        Ok(())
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
    /// home base no longer has. A device that keeps only some files leaves the PDF and figures
    /// of most papers for when they are opened.
    fn fetch_files(&self, home: &HomeBase, key: &str, refs: &[FileRef], report: &mut SyncReport) -> Result<()> {
        let Some(p) = self.db.find_by_key(key)? else { return Ok(()) };
        self.db.set_home_files(p.id, refs)?;
        let all = self.config.keeps_all_files() || at_hand(&p);
        self.fetch(home, &p, refs, all, report)
    }

    /// Fetch what is missing or differs of `refs`; without `all`, a PDF or figure that isn't
    /// here is left there.
    fn fetch(&self, home: &HomeBase, p: &Paper, refs: &[FileRef], all: bool, report: &mut SyncReport) -> Result<()> {
        for f in refs.iter().filter(|f| sync::shareable(&f.path)) {
            let dst = self.root.join(&f.path);
            if !all && heavy(&f.path) && !dst.is_file() {
                continue;
            }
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
        // Until the home base has looked for them itself, the ones here are the only ones.
        if keep.contains(format!("figures/{}/figures.json", p.key).as_str())
            && let Ok(entries) = std::fs::read_dir(self.figures_dir(&p.key)) {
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

    /// Whether some of a paper's files are on the home base and not here.
    pub fn files_away(&self, id: i64) -> Result<bool> {
        Ok(self.has_home_base() && self.db.home_files(id)?.iter().any(|f| !self.root.join(&f.path).is_file()))
    }

    /// Bring a paper's PDF and figures here from the home base: it is being opened. When that
    /// makes more than a device keeping only some files should hold, those of the papers
    /// opened longest ago go.
    pub fn fetch_paper(&self, id: i64) -> Result<()> {
        let p = self.db.paper(id)?;
        let refs = self.db.home_files(id)?;
        self.fetch(&self.home_base()?, &p, &refs, true, &mut SyncReport::default())?;
        self.opened(id)?;
        self.trim_files(KEPT, Some(id))
    }

    /// Note that a paper's files are in use: its PDF's date says when.
    pub fn opened(&self, id: i64) -> Result<()> {
        if let Some(pdf) = self.db.paper(id)?.pdf.filter(|_| self.has_home_base() && !self.config.keeps_all_files())
            && let Ok(f) = std::fs::File::options().append(true).open(self.root.join(pdf))
        {
            f.set_modified(std::time::SystemTime::now())?;
        }
        Ok(())
    }

    /// Have every file the home base has fetched at the next sync (the person now wants all).
    pub fn fetch_everything(&self) -> Result<()> {
        let mut files = self.pending_files();
        for p in self.db.papers()? {
            if self.files_away(p.id)? && !files.iter().any(|(k, _)| *k == p.key) {
                files.push((p.key.clone(), self.db.home_files(p.id)?));
            }
        }
        self.save_pending_files(&files)
    }

    /// On a device that keeps only some files: while its PDFs and figures take more than
    /// `limit` bytes, remove those of the papers opened longest ago, but not `keep`'s. Only a
    /// file the home base has just the same is removed.
    fn trim_files(&self, limit: u64, keep: Option<i64>) -> Result<()> {
        if self.config.keeps_all_files() || !self.has_home_base() {
            return Ok(());
        }
        let mut held = Vec::new();
        for p in self.db.papers()? {
            let files: Vec<FileRef> = self.db.home_files(p.id)?.into_iter().filter(|f| heavy(&f.path) && self.root.join(&f.path).is_file()).collect();
            let size: u64 = files.iter().map(|f| f.size).sum();
            let used = files.iter().filter_map(|f| std::fs::metadata(self.root.join(&f.path)).ok()?.modified().ok()).max();
            held.push((used, p.id, size, files));
        }
        let mut total: u64 = held.iter().map(|h| h.2).sum();
        held.sort_by_key(|h| (h.0, h.1));
        for (_, id, size, files) in held {
            if total <= limit {
                break;
            }
            if Some(id) == keep || size == 0 {
                continue;
            }
            for f in &files {
                if sync::file_ref(&self.root, &f.path).is_ok_and(|here| here.hash == f.hash) {
                    std::fs::remove_file(self.root.join(&f.path))?;
                }
            }
            total -= size;
        }
        Ok(())
    }
}

/// How much a device that keeps only some files holds of PDFs and figures.
const KEPT: u64 = 1_000_000_000;
/// How long a new paper on the To read shelf counts as at hand.
const NEW_FOR: i64 = 30 * 86_400;

/// A PDF or figure: what a phone doesn't keep for every paper. The extracted text is small, and
/// is searched and quoted from.
fn heavy(path: &str) -> bool {
    !path.starts_with("text/")
}

/// The papers whose files a phone fetches before they are opened: those being read, starred,
/// or new and waiting to be read.
fn at_hand(p: &Paper) -> bool {
    match p.read_state {
        ReadState::Reading => true,
        ReadState::ToRead => p.starred || crate::db::now() - p.added_at < NEW_FOR,
        _ => p.starred,
    }
}

/// How a device stands with its home base, for the person to see.
#[derive(Clone, Debug, Default)]
pub struct HomeState {
    /// Whether the last call got through.
    pub reached: bool,
    /// A sync is under way.
    pub syncing: bool,
    /// Why the last call or sync failed.
    pub error: Option<String>,
    pub status: BaseStatus,
    /// The home base's reading queue, in this copy's papers.
    pub queue: View,
    /// What waits to be sent, in words.
    pub waiting: Vec<String>,
    /// The new papers among them (see [`Library::adding`]).
    pub adding: Vec<String>,
    /// When this copy was last known to be up to date (0: never).
    pub synced_at: i64,
}

pub enum HomeEvent {
    State(Box<HomeState>),
    /// A sync ended; the library here may have changed.
    Synced(SyncReport),
}

/// How often the home base is asked for news: while it reads, while it doesn't, and while it
/// can't be reached.
const NEWS_READING: Duration = Duration::from_secs(3);
const NEWS_IDLE: Duration = Duration::from_secs(20);
const NEWS_AWAY: Duration = Duration::from_secs(30);

/// Stay in step with the home base named in the settings: ask it for news every so often, and
/// at once when `wake` says something changed here, and sync when either side has something
/// new. With no home base set, wait for one. Returns when `wake`'s other end is gone; call it on
/// a thread of its own.
pub fn follow(root: &Path, wake: &Receiver<()>, on: &mut dyn FnMut(HomeEvent)) {
    let mut lib = match Library::open(root) {
        Ok(l) => l,
        Err(e) => return on(HomeEvent::State(Box::new(HomeState { error: Some(format!("{e:#}")), ..HomeState::default() }))),
    };
    // A device's own change log is not read by anyone.
    let _ = lib.db.compact_changes();
    let mut home: Option<(String, HomeBase)> = None;
    let mut state = HomeState::default();
    loop {
        // As they are now: the home base, and which files are kept here.
        lib.config = Config::load();
        let setting = lib.config.home_base.trim().to_string();
        let wait = if setting.is_empty() {
            if home.take().is_some() || state.error.is_some() {
                state = HomeState::default();
                on(HomeEvent::State(Box::new(state.clone())));
            }
            None
        } else {
            if home.as_ref().is_none_or(|(s, _)| *s != setting) {
                state = HomeState { synced_at: lib.db.meta("synced_at").ok().flatten().and_then(|s| s.parse().ok()).unwrap_or(0), ..HomeState::default() };
                home = HomeBase::new(&setting).map_err(|e| state.error = Some(format!("{e:#}"))).ok().map(|h| (setting, h));
            }
            let before = queue_mark(&state.queue);
            if let Some((_, h)) = &home {
                let r = catch_up(&lib, h, &mut state, on);
                state.syncing = false;
                match r {
                    Ok(()) => {
                        state.reached = true;
                        state.error = None;
                        state.synced_at = crate::db::now();
                        let _ = lib.db.set_meta("synced_at", &state.synced_at.to_string());
                    }
                    Err(e) => {
                        state.reached = !e.is::<Unreachable>();
                        state.error = Some(format!("{e:#}"));
                        state.queue = View::default();
                    }
                }
            }
            state.waiting = lib.waiting_for_home().unwrap_or_default();
            state.adding = lib.adding().unwrap_or_default();
            on(HomeEvent::State(Box::new(state.clone())));
            let reading = state.queue.running.is_some() || !state.queue.waiting.is_empty() && !state.queue.paused && state.queue.held.is_none();
            // A queue that just moved has results on their way.
            let moved = queue_mark(&state.queue) != before;
            Some(if state.error.is_some() { NEWS_AWAY } else if reading || moved { NEWS_READING } else { NEWS_IDLE })
        };
        let gone = match wait {
            None => wake.recv().is_err(),
            Some(t) => matches!(wake.recv_timeout(t), Err(RecvTimeoutError::Disconnected)),
        };
        if gone {
            return;
        }
        // Several changes at once are one reason to sync.
        while wake.try_recv().is_ok() {}
    }
}

/// What tells two looks at a queue apart: the paper being read, how many wait, how many are
/// done, and the last of those (only so many are kept).
fn queue_mark(q: &View) -> (Option<i64>, usize, usize, Option<(i64, Duration)>) {
    (q.running.as_ref().map(|r| r.id), q.waiting.len(), q.done.len(), q.done.first().map(|d| (d.id, d.took)))
}

/// Ask for news, sync if there is any or something waits here, and look at the queue.
fn catch_up(lib: &Library, home: &HomeBase, state: &mut HomeState, on: &mut dyn FnMut(HomeEvent)) -> Result<()> {
    state.status = lib.status_of(home)?;
    let since = lib.db.meta("since")?.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    if !lib.joined(&state.status)? || state.status.went_back || since != state.status.latest || lib.has_waiting()? {
        state.syncing = true;
        state.reached = true;
        // A big PDF takes a while to send: say what is on its way.
        state.adding = lib.adding()?;
        on(HomeEvent::State(Box::new(state.clone())));
        let report = lib.sync_with(home, &state.status)?;
        on(HomeEvent::Synced(report));
    }
    state.queue = lib.queue_view(&home.queue()?);
    Ok(())
}

impl Library {
    /// The home base the settings name.
    pub fn home_base(&self) -> Result<HomeBase> {
        HomeBase::new(&self.config.home_base)
    }

    /// Add what the person typed or dropped through the home base: a PDF on this device is sent
    /// there; a DOI, arXiv id or link is fetched there.
    pub fn send_input(&self, input: &str) -> Result<()> {
        let path = expand(input.trim());
        if path.is_file() { self.send_pdf(None, &path) } else { self.send(Op::AddPaper { input: input.trim().to_string() }) }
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
    fn a_phone_lets_go_of_the_files_opened_longest_ago() {
        let dir = std::env::temp_dir().join(format!("papyrus-trim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::open(&dir).unwrap();
        lib.config.home_base = "homebase".into();
        lib.config.keep_files = "some".into();
        let mut ids = Vec::new();
        for (i, key) in ["old2000", "mid2001", "new2002", "own2003"].iter().enumerate() {
            let rel = format!("pdfs/{key}.pdf");
            std::fs::write(dir.join(&rel), vec![i as u8; 100]).unwrap();
            let f = std::fs::File::options().append(true).open(dir.join(&rel)).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_secs(1000 - i as u64 * 100)).unwrap();
            let id = lib.db.insert(&Paper { key: key.to_string(), pdf: Some(rel.clone()), ..Paper::default() }).unwrap();
            // The home base doesn't have the last one.
            if i < 3 {
                lib.db.set_home_files(id, &[sync::file_ref(&dir, &rel).unwrap()]).unwrap();
            }
            ids.push(id);
        }
        let here = |lib: &Library| -> Vec<bool> { ids.iter().map(|id| lib.root.join(lib.db.paper(*id).unwrap().pdf.unwrap()).is_file()).collect() };
        lib.trim_files(300, None).unwrap();
        assert_eq!(here(&lib), [true; 4], "within the limit");
        lib.opened(ids[0]).unwrap();
        lib.trim_files(200, None).unwrap();
        assert_eq!(here(&lib), [true, false, true, true], "the one opened longest ago went");
        assert!(lib.files_away(ids[1]).unwrap() && !lib.files_away(ids[0]).unwrap());
        lib.trim_files(0, Some(ids[2])).unwrap();
        assert_eq!(here(&lib), [false, false, true, true], "not the one being opened, nor what only this device has");
        lib.config.keep_files = "all".into();
        lib.trim_files(0, None).unwrap();
        assert_eq!(here(&lib), [false, false, true, true]);
        lib.fetch_everything().unwrap();
        assert_eq!(lib.pending_files().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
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
        let pdf = dir.join("dropped.pdf");
        std::fs::write(&pdf, b"%PDF-1.7").unwrap();
        lib.send_input(&pdf.display().to_string()).unwrap();
        lib.send_pdf(Some("a2020"), &pdf).unwrap();
        assert_eq!(lib.adding().unwrap(), ["dropped.pdf", "10.1000/xyz"], "new papers, not a PDF for one that is here");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
