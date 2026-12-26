//! The home base: one long-running process that holds the library, reads papers with the
//! harness its settings name, and answers the devices that sync with it.
//!
//! It listens only on the machine's Tailscale address (or, for tests and trying it out, on
//! `127.0.0.1`), and on a Tailscale address serves only devices of the Tailscale user that
//! owns the machine. Everything else is refused before a request is read. A web page open in a
//! browser on one of those devices is refused too: it is not the owner asking.
//!
//! ```text
//! GET  /v1/status?since=N&run=ID   version, reader, queue, latest change; and whether the library
//!                                  went back to a backup since a device synced up to N
//! GET  /v1/changes?since=N&limit=M records changed after N, as they are now (sync pull)
//! POST /v1/ops                     {"ops": [...], "ids": [...]}: a device's edits and requests (sync
//!                                  push); one whose id was seen before is not made again
//! GET  /v1/files/<path>            a paper's PDF, text or figure; ETag is its content hash
//! GET  /v1/backup                  every file of the library, with its size and time
//! GET  /v1/backup/library.db       a copy of its index as it stands
//! GET  /v1/backup/file?path=<path> one of those files
//! PUT  /v1/pdfs/<key>              the PDF for a paper (one that needs it, say), then read it
//! POST /v1/pdfs?name=<file name>   a new paper from a PDF, then read it
//! PUT  /v1/reading                {"harness", "model", "effort", "show_figures"}: how it reads from now on
//! GET  /v1/queue                   what is being read and what waits
//! GET  /v1/papers                  every paper's key, DOI and PDF hash
//! POST /v1/import                  merge a .papyrus export into the library
//! POST /v1/ask                     {"question": ...}: start a question, answered as a job
//! POST /v1/compare                 {"keys": [...], "focus": ...}: start a comparison
//! GET  /v1/jobs/<id>               a question's or comparison's state and answer
//! ```

mod http;
pub mod tailscale;

use anyhow::{Context, Result, anyhow, bail};
use papyrus_core::backup;
use papyrus_core::homebase::{PaperId, Reading, Taken};
use papyrus_core::queue::{self, Event, Job, Outcome, Queue};
use papyrus_core::sync::{self, Op, PROTOCOL};
use papyrus_core::{Config, Harness, Library, Status};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use http::{Listener, Request, Response, Service};

/// The port when none is given.
pub use papyrus_core::homebase::DEFAULT_PORT;
/// Open libraries kept for the next requests.
const SPARE: usize = 4;
/// The most a pull returns at once.
const PAGE: usize = 200;
const MAX_JSON: u64 = 16 << 20;
const MAX_PDF: u64 = 512 << 20;
/// A device's whole library, PDFs included.
const MAX_IMPORT: u64 = 16 << 30;
/// How long Tailscale's answer about a caller is trusted.
const WHO_KEPT: Duration = Duration::from_secs(300);
/// How long an edit's id is remembered, in seconds: longer than a device waits to send it again.
const EDITS_KEPT: i64 = 365 * 86_400;
const UPKEEP_EVERY: Duration = Duration::from_secs(10);

pub struct Options {
    pub root: PathBuf,
    /// Where to listen: `None` for this machine's Tailscale address. Only a Tailscale address
    /// or a loopback one is accepted.
    pub address: Option<IpAddr>,
    pub port: u16,
    /// Run the inbox and feed checks (off in tests).
    pub upkeep: bool,
}

/// Who may call.
enum Guard {
    /// Listening on loopback: only this machine can reach it.
    Loopback,
    /// Listening on the tailnet: only the owner's own devices.
    Tailnet { exe: PathBuf, owner: String, seen: Mutex<HashMap<IpAddr, (bool, Instant)>> },
}

impl Guard {
    fn allows(&self, peer: IpAddr) -> bool {
        match self {
            Guard::Loopback => peer.is_loopback(),
            Guard::Tailnet { exe, owner, seen } => {
                if !tailscale::in_tailnet_range(peer) {
                    return false;
                }
                if let Some((ok, at)) = seen.lock().unwrap_or_else(|e| e.into_inner()).get(&peer)
                    && at.elapsed() < WHO_KEPT
                {
                    return *ok;
                }
                let ok = matches!(tailscale::user_of(exe, peer), Ok(Some(u)) if u == *owner);
                seen.lock().unwrap_or_else(|e| e.into_inner()).insert(peer, (ok, Instant::now()));
                ok
            }
        }
    }
}

enum JobState {
    Running,
    Done(String),
    Failed(String),
}

struct Shared {
    root: PathBuf,
    spare: Mutex<Vec<Library>>,
    /// Held while devices' edits are made, one sending at a time: one sent again while the first
    /// is still under way waits for it.
    edits: Mutex<()>,
    queue: Arc<Queue>,
    guard: Guard,
    serving: String,
    jobs: Arc<Mutex<HashMap<u64, JobState>>>,
    next_job: AtomicU64,
    /// Papers came in with PDFs whose figures are still to be found.
    figures: mpsc::Sender<()>,
}

/// A running home base.
pub struct Server {
    http: Listener,
}

impl Server {
    /// Open the library, listen, and start reading what waits.
    pub fn start(opts: Options) -> Result<Server> {
        let (ip, guard) = match opts.address {
            None => {
                let exe = tailscale::exe().context("Couldn't find the tailscale command. Papyrus serves only on Tailscale; install it, or pass --address 127.0.0.1 to try it on this machine")?;
                let ip = tailscale::own_ipv4(&exe)?;
                let owner = tailscale::own_user(&exe)?;
                (IpAddr::V4(ip), Guard::Tailnet { exe, owner, seen: Mutex::default() })
            }
            Some(ip) if ip.is_loopback() => (ip, Guard::Loopback),
            Some(ip) if tailscale::in_tailnet_range(ip) => {
                let exe = tailscale::exe().context("Couldn't find the tailscale command, which tells who is calling")?;
                let owner = tailscale::own_user(&exe)?;
                (ip, Guard::Tailnet { exe, owner, seen: Mutex::default() })
            }
            Some(ip) => bail!("{ip} is not a Tailscale address. Papyrus serves only on Tailscale (100.64.0.0/10), or on 127.0.0.1 to try it on this machine"),
        };
        let lib = Library::open(&opts.root)?;
        lib.db.compact_changes()?;
        lib.db.forget_edits_made(EDITS_KEPT)?;
        // A mark of this run, by which a device pointed at its own library notices.
        let serving = lib.begin_run()?;
        lib.db.set_meta("serving", &serving)?;
        let queue = Queue::new();
        // Papers left mid-reading when the home base last stopped are read again.
        for p in lib.db.papers()?.iter().filter(|p| p.status.busy()) {
            queue.push(Job::Process(p.id));
        }
        drop(lib);

        let (figures, wanted) = mpsc::channel();
        let shared = Arc::new(Shared { spare: Mutex::default(), edits: Mutex::default(), root: opts.root.clone(), queue: queue.clone(), guard, jobs: Arc::default(), serving, next_job: AtomicU64::new(1), figures });
        let http = Listener::start(SocketAddr::new(ip, opts.port), http::SILENCE, shared.clone()).with_context(|| format!("listening on {ip}:{}", opts.port))?;

        let root = opts.root.clone();
        std::thread::Builder::new().name("papyrus-pipeline".into()).spawn(move || {
            queue::run(&root, &queue, &mut |e| log_event(&root, e));
        })?;
        // Figures of papers that came with their readings: once now, then after each import.
        let root = opts.root.clone();
        std::thread::Builder::new().name("papyrus-figures".into()).spawn(move || {
            loop {
                if let Err(e) = Library::open(&root).and_then(|lib| lib.cut_missing_figures()) {
                    eprintln!("figures: {e:#}");
                }
                if wanted.recv().is_err() {
                    return;
                }
                while wanted.try_recv().is_ok() {}
            }
        })?;
        if opts.upkeep {
            std::thread::Builder::new().name("papyrus-upkeep".into()).spawn(move || upkeep(&shared))?;
        }
        Ok(Server { http })
    }

    pub fn addr(&self) -> SocketAddr {
        self.http.addr()
    }

    /// Answer requests until the process ends.
    pub fn wait(self) {
        self.http.wait();
    }

    /// Take no more requests (the reading in progress goes on to its end).
    pub fn stop(self) {
        self.http.stop();
    }
}

fn log_event(root: &Path, e: Event) {
    let key = |id: i64| Library::open(root).and_then(|l| Ok(l.db.paper(id)?.key)).unwrap_or_else(|_| id.to_string());
    match e {
        Event::Progress(id, status, msg) if matches!(status, Status::Summarizing | Status::Failed | Status::NeedsPdf) => eprintln!("[{}] {}: {msg}", key(id), status.label()),
        Event::Progress(..) => {}
        Event::Finished(id, outcome) => eprintln!("[{}] {}", key(id), match outcome { Outcome::Read => "read", Outcome::Failed => "failed", Outcome::Stopped => "stopped" }),
        Event::Held(id, why) => eprintln!("[{}] waiting: {why}", key(id)),
        Event::Error(msg) => eprintln!("reading: {msg}"),
    }
}

/// The inbox, and followed topics every six hours or when a device asks.
fn upkeep(shared: &Shared) {
    loop {
        if let Ok(lib) = Library::open(&shared.root) {
            match lib.import_folder(&lib.inbox(), true) {
                Ok((ids, errors)) => {
                    for id in ids {
                        shared.queue.push(Job::Process(id));
                    }
                    for e in errors {
                        eprintln!("inbox: {e}");
                    }
                }
                Err(e) => eprintln!("inbox: {e:#}"),
            }
            if let Err(e) = lib.check_due_feeds() {
                eprintln!("checking topics: {e:#}");
            }
        }
        std::thread::sleep(UPKEEP_EVERY);
    }
}

/// A failed request: its HTTP status and what to tell the device.
struct Fail(u16, String);

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Fail {
        Fail(500, format!("{e:#}"))
    }
}

fn bad(msg: impl Into<String>) -> Fail {
    Fail(400, msg.into())
}

enum Reply {
    Json(Value),
    File(PathBuf, String),
    Open(std::fs::File),
    NotModified,
}

impl Service for Shared {
    fn admits(&self, peer: IpAddr) -> bool {
        self.guard.allows(peer)
    }

    fn answer(&self, req: &mut Request) -> Response {
        let spare = self.spare.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let lib = match spare.map_or_else(|| Library::open(&self.root), Ok) {
            // The settings may have changed since it was opened.
            Ok(lib) => Library { config: Config::load(), ..lib },
            Err(e) => {
                eprintln!("opening the library: {e:#}");
                return failure(&Fail(500, "The library could not be opened".into()));
            }
        };
        let res = handle(self, &lib, req);
        let mut spare = self.spare.lock().unwrap_or_else(|e| e.into_inner());
        if spare.len() < SPARE {
            spare.push(lib);
        }
        res
    }
}

/// Refuse what a web page sends. A browser names the page a request comes from in `Origin`, and
/// in `Host` the name it was sent to: a page that had its own name lead here would show there.
fn from_a_page(req: &Request) -> Option<Fail> {
    if req.header("Origin").is_some() {
        return Some(Fail(403, "Web pages may not use this home base".into()));
    }
    let host = req.header("Host").filter(|h| !names_this_machine(h))?;
    Some(Fail(403, format!("{host} is not a name this home base answers to. Use the machine's Tailscale name or address")))
}

/// Whether a `Host` is one nobody outside can point here: an address, a name without a domain,
/// or a tailnet's.
fn names_this_machine(host: &str) -> bool {
    if host.parse::<SocketAddr>().is_ok() || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok() {
        return true;
    }
    let name = host.split(':').next().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    !name.contains('.') || name.ends_with(".ts.net")
}

fn failure(Fail(status, msg): &Fail) -> Response {
    reply_json(&json!({ "error": msg }), *status)
}

fn reply_json(v: &Value, status: u16) -> Response {
    Response::new(status, serde_json::to_vec(v).unwrap_or_default()).with("Content-Type", "application/json")
}

fn handle(shared: &Shared, lib: &Library, req: &mut Request) -> Response {
    let method = req.method.clone();
    let url = req.url.clone();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let path = path.trim_end_matches('/').to_string();
    let query: HashMap<String, String> = query.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), decode(v))).collect();
    let started = Instant::now();
    let result = match from_a_page(req) {
        Some(no) => Err(no),
        None => route(shared, lib, req, &method, &path, &query),
    };
    let status = match &result {
        Ok(Reply::NotModified) => 304,
        Ok(_) => 200,
        Err(Fail(s, _)) => *s,
    };
    if method != "GET" || status >= 400 {
        eprintln!("{method} {path} {status} ({} ms)", started.elapsed().as_millis());
    }
    match result {
        Ok(Reply::Json(v)) => reply_json(&v, 200),
        Ok(Reply::NotModified) => Response::new(304, ""),
        Ok(Reply::File(path, hash)) => match std::fs::File::open(&path) {
            Ok(f) => Response::file(f).with("Content-Type", content_type(&path)).with("ETag", format!("\"{hash}\"")),
            Err(_) => failure(&Fail(404, "That file is gone".into())),
        },
        Ok(Reply::Open(f)) => Response::file(f).with("Content-Type", "application/octet-stream"),
        Err(no) => failure(&no),
    }
}

/// A file of the library by its path in it, wherever links lead.
fn own_file(lib: &Library, rel: &str) -> Result<PathBuf, Fail> {
    let file = lib.root.join(rel);
    let inside = matches!((file.canonicalize(), lib.root.canonicalize()), (Ok(f), Ok(r)) if f.starts_with(&r));
    if inside && file.is_file() { Ok(file) } else { Err(Fail(404, "No such file".into())) }
}

fn route(shared: &Shared, lib: &Library, req: &mut Request, method: &str, path: &str, query: &HashMap<String, String>) -> Result<Reply, Fail> {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method, segs.as_slice()) {
        ("GET", ["v1", "status"]) => status(shared, lib, query),
        ("GET", ["v1", "changes"]) => {
            let since = query.get("since").map_or(Ok(0), |s| s.parse::<i64>()).map_err(|_| bad("since must be a number"))?;
            let limit = query.get("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(PAGE).clamp(1, PAGE);
            let changes = sync::Changes { run: shared.serving.clone(), ..lib.changes(since, limit)? };
            Ok(Reply::Json(serde_json::to_value(changes).map_err(anyhow::Error::from)?))
        }
        ("POST", ["v1", "ops"]) => {
            #[derive(Deserialize)]
            struct Body {
                ops: Vec<Value>,
                #[serde(default)]
                ids: Vec<String>,
            }
            let body: Body = json_body(req)?;
            // One that a newer Papyrus sends and this one doesn't know must not hold up the rest.
            let mut ops: Vec<Option<Op>> = body.ops.into_iter().map(|op| serde_json::from_value(op).ok()).collect();
            // Links are looked up before anyone else has to wait, and not for long.
            let started = Instant::now();
            for op in ops.iter_mut().flatten() {
                if let Op::AddPaper { input } = op
                    && started.elapsed() < Duration::from_secs(30)
                {
                    *input = papyrus_core::fetch::resolve_link(input);
                }
            }
            let _one = shared.edits.lock().unwrap_or_else(|e| e.into_inner());
            let results = sync::apply_all(lib, &shared.queue, &ops, &body.ids);
            if let Some((Some(op), r)) = ops.iter().zip(&results).find(|(_, r)| r.later) {
                eprintln!("{}: {}; the device sends it again", op.line(), r.error.as_deref().unwrap_or_default());
            }
            Ok(Reply::Json(json!({ "results": results, "latest": lib.db.latest_change()? })))
        }
        ("GET", ["v1", "files", rest @ ..]) => {
            let rel = rest.join("/");
            if !sync::shareable(&rel) {
                return Err(Fail(404, "No such file".into()));
            }
            let file = own_file(lib, &rel)?;
            let r = sync::file_ref(&lib.root, &rel)?;
            let wanted = req.header("If-None-Match").map(|h| h.trim_matches('"'));
            if wanted == Some(r.hash.as_str()) {
                return Ok(Reply::NotModified);
            }
            Ok(Reply::File(file, r.hash))
        }
        ("GET", ["v1", "backup"]) => Ok(Reply::Json(serde_json::to_value(lib.stored_files()?).map_err(anyhow::Error::from)?)),
        ("GET", ["v1", "backup", "library.db"]) => {
            let copy = upload_path(lib, "library.db")?;
            let opened = lib.db.copy_to(&copy).and_then(|_| Ok(std::fs::File::open(&copy)?));
            // Open, it can be read to its end; its name isn't needed.
            remove_upload(&copy);
            Ok(Reply::Open(opened?))
        }
        ("GET", ["v1", "backup", "file"]) => {
            let rel = query.get("path").filter(|p| backup::belongs(p)).ok_or_else(|| Fail(404, "No such file".into()))?;
            Ok(Reply::Open(std::fs::File::open(own_file(lib, rel)?).map_err(|_| Fail(404, "No such file".into()))?))
        }
        ("PUT", ["v1", "pdfs", key]) => {
            let p = lib.db.find_by_any_key(key)?.ok_or_else(|| Fail(404, format!("No paper {key} in the library")))?;
            let upload = receive_pdf(req, lib, "upload")?;
            let _one = shared.edits.lock().unwrap_or_else(|e| e.into_inner());
            let id = query.get("id").map(String::as_str).filter(|id| !id.is_empty());
            let mut failed = None;
            let r = sync::once(lib, id, || {
                Ok(match lib.attach_pdf(p.id, &upload) {
                    Ok(_) => {
                        shared.queue.push(Job::Process(p.id));
                        sync::Applied { ok: true, ..Default::default() }
                    }
                    // Not remembered: the device may send it again.
                    Err(e) => {
                        failed = Some(e);
                        sync::Applied { later: true, ..Default::default() }
                    }
                })
            });
            remove_upload(&upload);
            r?;
            match failed {
                Some(e) if e.is::<papyrus_core::library::PdfConflict>() => Err(Fail(409, e.to_string())),
                Some(e) => Err(e.into()),
                None => Ok(Reply::Json(json!({ "key": p.key }))),
            }
        }
        ("POST", ["v1", "pdfs"]) => {
            let name = query.get("name").map(|n| safe_name(n)).unwrap_or_else(|| "paper".into());
            let upload = receive_pdf(req, lib, &name)?;
            let r = lib.add(&upload.to_string_lossy()).and_then(|(id, here)| Ok((id, here, if here { lib.not_kept(id, &upload)? } else { None })));
            remove_upload(&upload);
            let (id, here, not_kept) = r?;
            // Refused, so that the device keeps it.
            if let Some(why) = not_kept {
                return Err(Fail(409, why));
            }
            if !here {
                shared.queue.push(Job::Process(id));
            }
            Ok(Reply::Json(json!({ "key": lib.db.paper(id)?.key, "new": !here })))
        }
        ("PUT", ["v1", "reading"]) => {
            let r: Reading = json_body(req)?;
            r.check().map_err(|e| bad(format!("{e:#}")))?;
            let _one = shared.edits.lock().unwrap_or_else(|e| e.into_inner());
            let picked = (!r.harness.is_empty()).then(|| Harness::parse(&r.harness));
            // One that isn't here would leave every paper unread.
            if let Some(h) = picked
                && lib.config.harness() != h
                && !lib.config.has_program(h)
            {
                return Err(bad(format!("{} isn't installed on the home base", h.program())));
            }
            let c = Config::change(|c| {
                if let Some(h) = picked {
                    c.harness = h.as_str().into();
                }
                c.set_model_of(c.harness(), r.model.clone());
                c.effort = r.effort.clone();
                c.show_figures = r.show_figures;
            })?;
            eprintln!("Reading with {} from now on", c.describe_reader());
            Ok(Reply::Json(json!({ "reader": c.describe_reader() })))
        }
        ("GET", ["v1", "queue"]) => Ok(Reply::Json(serde_json::to_value(lib.queue_state(&shared.queue.view())).map_err(anyhow::Error::from)?)),
        ("GET", ["v1", "papers"]) => {
            lib.backfill_hashes()?;
            let papers: Vec<PaperId> = lib.db.paper_ids()?;
            Ok(Reply::Json(serde_json::to_value(papers).map_err(anyhow::Error::from)?))
        }
        ("POST", ["v1", "import"]) => {
            let file = receive(req, lib, "papers.papyrus", MAX_IMPORT)?;
            let r = lib.import_archive(&file);
            remove_upload(&file);
            let r = r.map_err(|e| bad(format!("{e:#}")))?;
            let mut taken = Taken { errors: r.errors, ..Taken::default() };
            for (from, id) in r.placed {
                taken.placed.insert(from, lib.db.paper(id)?.key);
            }
            let _ = shared.figures.send(());
            Ok(Reply::Json(serde_json::to_value(taken).map_err(anyhow::Error::from)?))
        }
        ("POST", ["v1", "ask"]) => {
            #[derive(Deserialize)]
            struct Body {
                question: String,
            }
            let body: Body = json_body(req)?;
            if body.question.trim().is_empty() {
                return Err(bad("Ask a question"));
            }
            Ok(Reply::Json(json!({ "job": start_job(shared, move |lib| lib.ask(&body.question)) })))
        }
        ("POST", ["v1", "compare"]) => {
            #[derive(Deserialize)]
            struct Body {
                keys: Vec<String>,
                #[serde(default)]
                focus: String,
            }
            let body: Body = json_body(req)?;
            let ids = body.keys.iter().map(|k| lib.db.find_by_key(k)?.map(|p| p.id).ok_or_else(|| anyhow!("No paper {k} in the library"))).collect::<Result<Vec<i64>>>().map_err(|e| bad(format!("{e:#}")))?;
            if ids.len() < 2 {
                return Err(bad("Pick at least two papers to compare"));
            }
            Ok(Reply::Json(json!({ "job": start_job(shared, move |lib| lib.compare(&ids, &body.focus).map(|(text, _)| text)) })))
        }
        ("GET", ["v1", "jobs", id]) => {
            let id: u64 = id.parse().map_err(|_| Fail(404, "No such job".into()))?;
            let jobs = shared.jobs.lock().unwrap_or_else(|e| e.into_inner());
            Ok(Reply::Json(match jobs.get(&id) {
                Some(JobState::Running) => json!({ "state": "running" }),
                Some(JobState::Done(answer)) => json!({ "state": "done", "answer": answer }),
                Some(JobState::Failed(error)) => json!({ "state": "failed", "error": error }),
                None => return Err(Fail(404, "No such job".into())),
            }))
        }
        _ => Err(Fail(404, format!("No {method} {path}"))),
    }
}

fn status(shared: &Shared, lib: &Library, query: &HashMap<String, String>) -> Result<Reply, Fail> {
    let since = query.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    let went_back = lib.went_back(query.get("run").map_or("", String::as_str), since)?;
    let config = Config::load();
    let view = shared.queue.view();
    let key = |id: i64| lib.db.paper(id).map(|p| p.key).ok();
    Ok(Reply::Json(json!({
        "protocol": PROTOCOL,
        "version": env!("CARGO_PKG_VERSION"),
        "library": lib.db.library_id()?,
        "serving": shared.serving,
        "went_back": went_back,
        "reader": config.describe_reader(),
        "harness": config.harness().as_str(),
        "model": config.reading_model(),
        "effort": config.reading_effort(),
        "show_figures": config.show_figures,
        "reading_settable": true,
        "readers": Harness::ALL.map(|h| json!({ "harness": h.as_str(), "model": config.model_of(h), "installed": config.has_program(h) })),
        "latest": lib.db.latest_change()?,
        "papers": lib.db.paper_count()?,
        "queue": {
            "reading": view.running.as_ref().and_then(|r| key(r.id)),
            "waiting": view.waiting.len(),
            "paused": view.paused,
            "held": view.held,
        },
    })))
}

/// Run a question or comparison on a thread of its own; its answer is kept under the job's id.
fn start_job(shared: &Shared, work: impl FnOnce(&Library) -> Result<String> + Send + 'static) -> u64 {
    let id = shared.next_job.fetch_add(1, Ordering::SeqCst);
    shared.jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, JobState::Running);
    let root = shared.root.clone();
    let jobs = shared.jobs.clone();
    std::thread::spawn(move || {
        let r = Library::open(&root).and_then(|lib| work(&lib));
        let state = match r {
            Ok(answer) => JobState::Done(answer),
            Err(e) => JobState::Failed(format!("{e:#}")),
        };
        jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, state);
    });
    id
}

fn json_body<T: serde::de::DeserializeOwned>(req: &mut Request) -> Result<T, Fail> {
    // A page may send other kinds without the browser asking first.
    if !req.header("Content-Type").is_some_and(|t| t.to_ascii_lowercase().starts_with("application/json")) {
        return Err(bad("Send this as application/json"));
    }
    let mut buf = Vec::new();
    req.take(MAX_JSON + 1).read_to_end(&mut buf).map_err(|e| bad(format!("reading the request: {e}")))?;
    if buf.len() as u64 > MAX_JSON {
        return Err(Fail(413, "Too large".into()));
    }
    serde_json::from_slice(&buf).map_err(|e| bad(format!("Not a request this home base understands: {e}")))
}

/// Save an uploaded PDF (the name becomes the paper's first title) and return its path.
fn receive_pdf(req: &mut Request, lib: &Library, name: &str) -> Result<PathBuf, Fail> {
    let path = receive(req, lib, &format!("{name}.pdf"), MAX_PDF)?;
    let mut head = [0u8; 5];
    let is_pdf = std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"%PDF-";
    if !is_pdf {
        remove_upload(&path);
        return Err(bad("That is not a PDF"));
    }
    Ok(path)
}

/// A place for a passing file, `.papyrus/uploads/<n>/<name>`; [`remove_upload`] when done.
fn upload_path(lib: &Library, name: &str) -> Result<PathBuf, Fail> {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = lib.root.join(".papyrus").join("uploads").join(format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).map_err(|e| Fail(500, format!("creating {}: {e}", dir.display())))?;
    Ok(dir.join(name))
}

/// Save what a request carries; [`remove_upload`] when done.
fn receive(req: &mut Request, lib: &Library, name: &str, max: u64) -> Result<PathBuf, Fail> {
    let path = upload_path(lib, name)?;
    let fail = |status: u16, msg: String| {
        remove_upload(&path);
        Fail(status, msg)
    };
    let mut file = std::fs::File::create(&path).map_err(|e| fail(500, format!("saving the file: {e}")))?;
    let n = std::io::copy(&mut req.take(max + 1), &mut file).map_err(|e| fail(500, format!("receiving the file: {e}")))?;
    drop(file);
    if n > max {
        return Err(fail(413, "That file is too large".into()));
    }
    Ok(path)
}

/// Remove an upload with its folder.
fn remove_upload(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A file name of letters, digits, spaces, `-` and `_`, without its `.pdf`.
fn safe_name(name: &str) -> String {
    let stem = name.strip_suffix(".pdf").or_else(|| name.strip_suffix(".PDF")).unwrap_or(name);
    let s: String = stem.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).take(120).collect();
    if s.trim().is_empty() { "paper".into() } else { s.trim().to_string() }
}

/// `%XX` and `+` in a query value.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(v) => {
                    out.push(v);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("json") => "application/json",
        Some("md") => "text/markdown; charset=utf-8",
        _ => "application/octet-stream",
    }
}
