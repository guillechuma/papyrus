//! The home base: one long-running process that holds the library, reads papers with the
//! harness its settings name, and answers the devices that sync with it.
//!
//! It listens only on the machine's Tailscale address (or, for tests and trying it out, on
//! `127.0.0.1`), and on a Tailscale address serves only devices of the Tailscale user that
//! owns the machine. Everything else is refused before a request is read.
//!
//! ```text
//! GET  /v1/status                  version, reader, queue, latest change
//! GET  /v1/changes?since=N&limit=M records changed after N, as they are now (sync pull)
//! POST /v1/ops                     {"ops": [...]}: a device's edits and requests (sync push)
//! GET  /v1/files/<path>            a paper's PDF, text or figure; ETag is its content hash
//! PUT  /v1/pdfs/<key>              the PDF for a paper (one that needs it, say), then read it
//! POST /v1/pdfs?name=<file name>   a new paper from a PDF, then read it
//! GET  /v1/queue                   what is being read and what waits
//! POST /v1/ask                     {"question": ...}: start a question, answered as a job
//! POST /v1/compare                 {"keys": [...], "focus": ...}: start a comparison
//! GET  /v1/jobs/<id>               a question's or comparison's state and answer
//! ```

pub mod tailscale;

use anyhow::{Context, Result, anyhow, bail};
use papyrus_core::queue::{self, Event, Job, Outcome, Queue};
use papyrus_core::sync::{self, Op, PROTOCOL};
use papyrus_core::{Config, Library, Status};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response};

/// The port when none is given.
pub use papyrus_core::homebase::DEFAULT_PORT;
/// Threads answering requests; readings, questions and upkeep have their own.
const WORKERS: usize = 4;
/// The most a pull returns at once.
const PAGE: usize = 200;
const MAX_JSON: u64 = 16 << 20;
const MAX_PDF: u64 = 512 << 20;
/// How long Tailscale's answer about a caller is trusted.
const WHO_KEPT: Duration = Duration::from_secs(300);
const FEEDS_EVERY: i64 = 6 * 3600;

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
    queue: Arc<Queue>,
    guard: Guard,
    jobs: Arc<Mutex<HashMap<u64, JobState>>>,
    next_job: AtomicU64,
}

/// A running home base.
pub struct Server {
    http: Arc<tiny_http::Server>,
    addr: SocketAddr,
    workers: Vec<std::thread::JoinHandle<()>>,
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
        let queue = Queue::new();
        // Papers left mid-reading when the home base last stopped are read again.
        for p in lib.db.papers()?.iter().filter(|p| p.status.busy()) {
            queue.push(Job::Process(p.id));
        }
        drop(lib);

        let http = Arc::new(tiny_http::Server::http(SocketAddr::new(ip, opts.port)).map_err(|e| anyhow!("listening on {ip}:{}: {e}", opts.port))?);
        let addr = http.server_addr().to_ip().context("not listening on an IP address")?;
        let shared = Arc::new(Shared { root: opts.root.clone(), queue: queue.clone(), guard, jobs: Arc::default(), next_job: AtomicU64::new(1) });

        let root = opts.root.clone();
        std::thread::Builder::new().name("papyrus-pipeline".into()).spawn(move || {
            queue::run(&root, &queue, &mut |e| log_event(&root, e));
        })?;
        if opts.upkeep {
            let shared = shared.clone();
            std::thread::Builder::new().name("papyrus-upkeep".into()).spawn(move || upkeep(&shared))?;
        }
        let mut workers = Vec::new();
        for i in 0..WORKERS {
            let http = http.clone();
            let shared = shared.clone();
            workers.push(std::thread::Builder::new().name(format!("papyrus-http-{i}")).spawn(move || {
                let mut lib = None;
                while let Ok(req) = http.recv() {
                    if lib.is_none() {
                        lib = Library::open(&shared.root).map_err(|e| eprintln!("opening the library: {e:#}")).ok();
                    }
                    match &lib {
                        Some(lib) => handle(&shared, lib, req),
                        None => {
                            let _ = req.respond(Response::from_string("The library could not be opened").with_status_code(500));
                        }
                    }
                }
            })?);
        }
        Ok(Server { http, addr, workers })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Answer requests until the process ends.
    pub fn wait(self) {
        for w in self.workers {
            let _ = w.join();
        }
    }

    /// Stop answering requests (the reading in progress goes on to its end).
    pub fn stop(self) {
        for _ in &self.workers {
            self.http.unblock();
        }
        for w in self.workers {
            let _ = w.join();
        }
    }
}

fn log_event(root: &Path, e: Event) {
    let key = |id: i64| Library::open(root).and_then(|l| Ok(l.db.paper(id)?.key)).unwrap_or_else(|_| id.to_string());
    match e {
        Event::Progress(id, status, msg) if matches!(status, Status::Summarizing | Status::Failed | Status::NeedsPdf) => eprintln!("[{}] {}: {msg}", key(id), status.label()),
        Event::Progress(..) => {}
        Event::Finished(id, outcome) => eprintln!("[{}] {}", key(id), match outcome { Outcome::Read => "read", Outcome::Failed => "failed", Outcome::Stopped => "stopped" }),
        Event::Error(msg) => eprintln!("reading: {msg}"),
    }
}

/// The inbox, every half minute, and followed topics, every six hours.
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
            let stale = lib.db.feeds().unwrap_or_default().iter().any(|f| f.checked_at.is_none_or(|t| papyrus_core::db::now() - t > FEEDS_EVERY));
            if stale && let Err(e) = lib.check_feeds(None) {
                eprintln!("checking topics: {e:#}");
            }
        }
        std::thread::sleep(Duration::from_secs(30));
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
    NotModified,
}

fn handle(shared: &Shared, lib: &Library, mut req: Request) {
    let allowed = req.remote_addr().is_some_and(|a| shared.guard.allows(a.ip()));
    if !allowed {
        let _ = req.respond(Response::from_string("Not one of this library's devices").with_status_code(403));
        return;
    }
    let method = req.method().clone();
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let path = path.trim_end_matches('/').to_string();
    let query: HashMap<String, String> = query.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), decode(v))).collect();
    let started = Instant::now();
    let result = route(shared, lib, &mut req, &method, &path, &query);
    let status = match &result {
        Ok(Reply::NotModified) => 304,
        Ok(_) => 200,
        Err(Fail(s, _)) => *s,
    };
    if method != Method::Get || status >= 400 {
        eprintln!("{method} {path} {status} ({} ms)", started.elapsed().as_millis());
    }
    let json = |v: &Value, status: u16| {
        Response::from_data(serde_json::to_vec(v).unwrap_or_default()).with_status_code(status).with_header(header("Content-Type", "application/json"))
    };
    let _ = match result {
        Ok(Reply::Json(v)) => req.respond(json(&v, 200)),
        Ok(Reply::NotModified) => req.respond(Response::empty(304)),
        Ok(Reply::File(path, hash)) => match std::fs::File::open(&path) {
            Ok(f) => req.respond(Response::from_file(f).with_header(header("Content-Type", content_type(&path))).with_header(header("ETag", &format!("\"{hash}\"")))),
            Err(_) => req.respond(json(&json!({ "error": "That file is gone" }), 404)),
        },
        Err(Fail(status, msg)) => req.respond(json(&json!({ "error": msg }), status)),
    };
}

fn route(shared: &Shared, lib: &Library, req: &mut Request, method: &Method, path: &str, query: &HashMap<String, String>) -> Result<Reply, Fail> {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method, segs.as_slice()) {
        (Method::Get, ["v1", "status"]) => status(shared, lib),
        (Method::Get, ["v1", "changes"]) => {
            let since = query.get("since").map_or(Ok(0), |s| s.parse::<i64>()).map_err(|_| bad("since must be a number"))?;
            let limit = query.get("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(PAGE).clamp(1, PAGE);
            Ok(Reply::Json(serde_json::to_value(lib.changes(since, limit)?).map_err(anyhow::Error::from)?))
        }
        (Method::Post, ["v1", "ops"]) => {
            #[derive(Deserialize)]
            struct Body {
                ops: Vec<Op>,
            }
            let body: Body = json_body(req)?;
            let results = sync::apply_all(lib, &shared.queue, &body.ops);
            Ok(Reply::Json(json!({ "results": results, "latest": lib.db.latest_change()? })))
        }
        (Method::Get, ["v1", "files", rest @ ..]) => {
            let rel = rest.join("/");
            if !sync::shareable(&rel) {
                return Err(Fail(404, "No such file".into()));
            }
            let file = lib.root.join(&rel);
            let inside = matches!((file.canonicalize(), lib.root.canonicalize()), (Ok(f), Ok(r)) if f.starts_with(&r));
            if !inside || !file.is_file() {
                return Err(Fail(404, "No such file".into()));
            }
            let r = sync::file_ref(&lib.root, &rel)?;
            let wanted = req.headers().iter().find(|h| h.field.equiv("If-None-Match")).map(|h| h.value.as_str().trim_matches('"').to_string());
            if wanted.as_deref() == Some(r.hash.as_str()) {
                return Ok(Reply::NotModified);
            }
            Ok(Reply::File(file, r.hash))
        }
        (Method::Put, ["v1", "pdfs", key]) => {
            let p = lib.db.find_by_key(key)?.ok_or_else(|| Fail(404, format!("No paper {key} in the library")))?;
            let upload = receive_pdf(req, lib, "upload")?;
            let r = lib.attach_pdf(p.id, &upload);
            let _ = std::fs::remove_file(&upload);
            r?;
            shared.queue.push(Job::Process(p.id));
            Ok(Reply::Json(json!({ "key": p.key })))
        }
        (Method::Post, ["v1", "pdfs"]) => {
            let name = query.get("name").map(|n| safe_name(n)).unwrap_or_else(|| "paper".into());
            let upload = receive_pdf(req, lib, &name)?;
            let r = lib.add(&upload.to_string_lossy());
            let _ = std::fs::remove_file(&upload);
            let (id, here) = r?;
            if !here {
                shared.queue.push(Job::Process(id));
            }
            Ok(Reply::Json(json!({ "key": lib.db.paper(id)?.key, "new": !here })))
        }
        (Method::Get, ["v1", "queue"]) => queue_view(shared, lib),
        (Method::Post, ["v1", "ask"]) => {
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
        (Method::Post, ["v1", "compare"]) => {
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
        (Method::Get, ["v1", "jobs", id]) => {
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

fn status(shared: &Shared, lib: &Library) -> Result<Reply, Fail> {
    let config = Config::load();
    let view = shared.queue.view();
    let key = |id: i64| lib.db.paper(id).map(|p| p.key).ok();
    Ok(Reply::Json(json!({
        "protocol": PROTOCOL,
        "version": env!("CARGO_PKG_VERSION"),
        "library": lib.db.library_id()?,
        "reader": config.describe_reader(),
        "harness": config.harness().as_str(),
        "latest": lib.db.latest_change()?,
        "papers": lib.db.papers()?.len(),
        "queue": {
            "reading": view.running.as_ref().and_then(|r| key(r.id)),
            "waiting": view.waiting.len(),
            "paused": view.paused,
        },
    })))
}

fn queue_view(shared: &Shared, lib: &Library) -> Result<Reply, Fail> {
    let view = shared.queue.view();
    let paper = |id: i64| lib.db.paper(id).ok().map(|p| json!({ "key": p.key, "title": p.display_title(), "status": p.status, "detail": p.status_detail }));
    Ok(Reply::Json(json!({
        "paused": view.paused,
        "reading": view.running.as_ref().map(|r| json!({ "paper": paper(r.id), "model": r.model, "effort": r.effort, "seconds": r.started.elapsed().as_secs() })),
        "waiting": view.waiting.iter().filter_map(|id| paper(*id)).collect::<Vec<_>>(),
        "done": view.done.iter().map(|d| json!({
            "paper": paper(d.id),
            "model": d.model,
            "effort": d.effort,
            "seconds": d.took.as_secs(),
            "outcome": match d.outcome { Outcome::Read => "read", Outcome::Failed => "failed", Outcome::Stopped => "stopped" },
        })).collect::<Vec<_>>(),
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
    let mut buf = Vec::new();
    req.as_reader().take(MAX_JSON + 1).read_to_end(&mut buf).map_err(|e| bad(format!("reading the request: {e}")))?;
    if buf.len() as u64 > MAX_JSON {
        return Err(Fail(413, "Too large".into()));
    }
    serde_json::from_slice(&buf).map_err(|e| bad(format!("Not a request this home base understands: {e}")))
}

/// Save an uploaded PDF under `.papyrus/uploads/<n>/<name>.pdf` (the name becomes the paper's
/// first title) and return its path.
fn receive_pdf(req: &mut Request, lib: &Library, name: &str) -> Result<PathBuf, Fail> {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = lib.root.join(".papyrus").join("uploads").join(format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).map_err(|e| Fail(500, format!("creating {}: {e}", dir.display())))?;
    let path = dir.join(format!("{name}.pdf"));
    let fail = |status: u16, msg: String| {
        let _ = std::fs::remove_dir_all(&dir);
        Fail(status, msg)
    };
    let mut file = std::fs::File::create(&path).map_err(|e| fail(500, format!("saving the PDF: {e}")))?;
    let n = std::io::copy(&mut req.as_reader().take(MAX_PDF + 1), &mut file).map_err(|e| fail(400, format!("receiving the PDF: {e}")))?;
    drop(file);
    if n > MAX_PDF {
        return Err(fail(413, "That PDF is too large".into()));
    }
    let mut head = [0u8; 5];
    let is_pdf = std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"%PDF-";
    if !is_pdf {
        return Err(fail(400, "That is not a PDF".into()));
    }
    Ok(path)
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

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).expect("a valid header")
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
