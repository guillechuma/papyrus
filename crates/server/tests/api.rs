//! The home base over HTTP, on 127.0.0.1 with a throwaway library and a stand-in reader: a
//! shell script in place of `claude` that answers with a fixed reading.

use papyrus_server::{Options, Server};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod common;
use common::pdf;

fn setup(name: &str) -> PathBuf {
    common::stand_in_reader();
    let dir = std::env::temp_dir().join(format!("papyrus-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start(dir: &Path) -> (Server, String) {
    let server = Server::start(Options { root: dir.join("lib"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let base = format!("http://{}", server.addr());
    (server, base)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

fn get(base: &str, path: &str) -> (u16, Value) {
    let mut r = agent().get(format!("{base}{path}")).call().unwrap();
    let status = r.status().as_u16();
    (status, r.body_mut().read_json().unwrap_or(Value::Null))
}

fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let mut r = agent().post(format!("{base}{path}")).send_json(body).unwrap();
    let status = r.status().as_u16();
    (status, r.body_mut().read_json().unwrap_or(Value::Null))
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_device_adds_reads_edits_and_syncs_through_the_home_base() {
    let dir = setup("flow");
    let (server, base) = start(&dir);

    let (s, status) = get(&base, "/v1/status");
    assert_eq!(s, 200);
    assert_eq!(status["protocol"], 1);
    assert_eq!(status["harness"], "claude");

    // A phone sends a PDF; the home base reads it.
    let mut r = agent().post(format!("{base}/v1/pdfs?name=bwa%20mem.pdf")).header("Content-Type", "application/pdf").send(&pdf()[..]).unwrap();
    assert_eq!(r.status().as_u16(), 200);
    let added: Value = r.body_mut().read_json().unwrap();
    assert_eq!(added["new"], true);
    let mut key = added["key"].as_str().unwrap().to_string();
    wait_for("the reading", || {
        let (_, c) = get(&base, "/v1/changes?since=0");
        c["changes"].as_array().unwrap().iter().any(|c| c["paper"]["status"] == "ready" && {
            key = c["id"].as_str().unwrap().to_string();
            true
        })
    });

    // A pull has it with its reading and its files; a file comes with its hash.
    let (_, pulled) = get(&base, "/v1/changes?since=0");
    let paper = pulled["changes"].as_array().unwrap().iter().find(|c| c["id"] == key.as_str()).unwrap()["paper"].clone();
    assert_eq!(paper["summary"]["tldr"], "Seed and extend alignment of short and long reads.");
    assert_eq!(paper["summary"]["model"], "stand-in");
    let pdf_ref = paper["files"].as_array().unwrap().iter().find(|f| f["path"].as_str().unwrap().starts_with("pdfs/")).unwrap().clone();
    let mut r = agent().get(format!("{base}/v1/files/{}", pdf_ref["path"].as_str().unwrap())).call().unwrap();
    let etag = r.headers().get("etag").unwrap().to_str().unwrap().to_string();
    assert_eq!(r.body_mut().read_to_vec().unwrap(), pdf());
    assert_eq!(etag, format!("\"{}\"", pdf_ref["hash"].as_str().unwrap()));
    let r = agent().get(format!("{base}/v1/files/{}", pdf_ref["path"].as_str().unwrap())).header("If-None-Match", &etag).call().unwrap();
    assert_eq!(r.status().as_u16(), 304, "a device that has the file gets nothing again");

    // A device pushes edits; another device's pull from where it was sees only them.
    let latest = pulled["latest"].as_i64().unwrap();
    let (s, pushed) = post(&base, "/v1/ops", json!({ "ops": [
        { "op": "star", "key": key, "on": true },
        { "op": "add_highlight", "key": key, "id": "phone-1", "page": 0, "quote": "Seed and extend" },
        { "op": "set_notes", "key": key, "notes": "From the phone" },
        { "op": "star", "key": "nobody2020", "on": true },
    ]}));
    assert_eq!(s, 200);
    let results = pushed["results"].as_array().unwrap();
    assert!(results[..3].iter().all(|r| r["ok"] == true) && results[3]["ok"] == false, "{results:?}");
    let (_, next) = get(&base, &format!("/v1/changes?since={latest}"));
    let changes = next["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "three edits to one paper are one change");
    assert_eq!(changes[0]["paper"]["starred"], true);
    assert_eq!(changes[0]["paper"]["highlights"][0]["id"], "phone-1");
    assert_eq!(changes[0]["paper"]["notes"], "From the phone");

    // A question is answered as a job.
    let (_, job) = post(&base, "/v1/ask", json!({ "question": "Which aligner is fastest?" }));
    let id = job["job"].as_u64().unwrap();
    let mut answer = Value::Null;
    wait_for("the answer", || {
        answer = get(&base, &format!("/v1/jobs/{id}")).1;
        answer["state"] != "running"
    });
    assert_eq!(answer["answer"], "BWA-MEM is the fastest of the aligners tested [li2013].", "{answer}");

    // Removing it reaches the other devices as a deletion.
    post(&base, "/v1/ops", json!({ "ops": [{ "op": "remove_paper", "key": key }] }));
    let (_, gone) = get(&base, &format!("/v1/changes?since={}", next["latest"]));
    assert_eq!(gone["changes"][0]["deleted"], true);

    // What a device may not do.
    for path in ["/v1/files/.papyrus/library.db", "/v1/files/pdfs/../.papyrus/library.db", "/v1/files/pdfs/%2e%2e/x", "/v1/nothing"] {
        assert_eq!(get(&base, path).0, 404, "{path}");
    }
    let r = agent().post(format!("{base}/v1/pdfs")).send(&b"not a pdf"[..]).unwrap();
    assert_eq!(r.status().as_u16(), 400);
    // An edit from a newer Papyrus is passed over, and those around it are made.
    let (s, r) = post(&base, "/v1/ops", json!({ "ops": [{ "op": "add_collection", "name": "One" }, { "op": "format_disk" }, { "op": "add_collection", "name": "Two" }] }));
    let went = |i: usize| (r["results"][i]["ok"] == true, r["results"][i]["unknown"] == true);
    assert_eq!((s, went(0), went(1), went(2)), (200, (true, false), (false, true), (true, false)), "{r}");

    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_tailscale_or_loopback_addresses_are_served() {
    common::stand_in_reader();
    let dir = std::env::temp_dir().join(format!("papyrus-server-refuse-{}", std::process::id()));
    for ip in ["0.0.0.0", "192.168.1.10", "::"] {
        let r = Server::start(Options { root: dir.clone(), address: Some(ip.parse().unwrap()), port: 0, upkeep: false });
        assert!(r.is_err_and(|e| e.to_string().contains("not a Tailscale address")), "{ip}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Send a request as it stands, and take the first of the answer.
fn raw(server: &Server, request: &str) -> String {
    let mut c = TcpStream::connect(server.addr()).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    c.write_all(request.as_bytes()).unwrap();
    let mut buf = [0u8; 4096];
    let n = c.read(&mut buf).expect("an answer");
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[test]
fn stalled_uploads_hold_up_nobody_else() {
    let dir = setup("stalled");
    let (server, _) = start(&dir);
    let held: Vec<TcpStream> = ["/v1/pdfs?name=x", "/v1/nothing"]
        .iter()
        .cycle()
        .take(12)
        .map(|path| {
            let mut c = TcpStream::connect(server.addr()).unwrap();
            c.write_all(format!("POST {path} HTTP/1.1\r\nHost: homebase\r\nContent-Length: 100000\r\n\r\n%PDF-1.4 and then the phone sleeps").as_bytes()).unwrap();
            c
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    assert!(raw(&server, "GET /v1/status HTTP/1.1\r\nHost: homebase\r\n\r\n").starts_with("HTTP/1.1 200"));
    assert!(t.elapsed() < Duration::from_secs(5));
    drop(held);
    server.stop();
}

#[test]
fn web_pages_are_refused() {
    let dir = setup("pages");
    let (server, base) = start(&dir);
    let lib = papyrus_core::Library::open(dir.join("lib")).unwrap();
    lib.db.insert(&papyrus_core::Paper { key: "k2020".into(), title: "T".into(), ..Default::default() }).unwrap();
    let body = json!({ "ops": [{ "op": "remove_paper", "key": "k2020" }] }).to_string();
    let post = |headers: &str| raw(&server, &format!("POST /v1/ops HTTP/1.1\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len()));
    let get = |host: &str| raw(&server, &format!("GET /v1/changes HTTP/1.1\r\nHost: {host}\r\n\r\n"));

    // As a page would send it, without the browser asking first; and by a name led here.
    assert!(post("Host: homebase:7420\r\nOrigin: https://evil.example\r\nContent-Type: text/plain\r\n").starts_with("HTTP/1.1 403"));
    assert!(post("Host: homebase:7420\r\nContent-Type: text/plain\r\n").starts_with("HTTP/1.1 400"));
    for host in ["evil.example", "evil.example:7420", "homebase.ts.net.evil.example", "1.2.3.4.evil.example"] {
        assert!(get(host).starts_with("HTTP/1.1 403"), "{host}");
    }
    assert_eq!(lib.db.paper_count().unwrap(), 1);

    // The names a device may use.
    for host in ["homebase", "homebase:7420", "homebase.tail1234.ts.net", "HomeBase.Tail1234.ts.net.:7420", "100.100.1.2:7420", "127.0.0.1", "[fd7a:115c:a1e0::1]:7420", "[fd7a:115c:a1e0::1]"] {
        assert!(get(host).starts_with("HTTP/1.1 200"), "{host}");
    }
    assert_eq!(self::post(&base, "/v1/ops", serde_json::from_str(&body).unwrap()).0, 200);
    assert_eq!(lib.db.paper_count().unwrap(), 0);
    server.stop();
}
