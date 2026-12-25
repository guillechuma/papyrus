//! The program itself, run as a script or an agent runs it: alone, and with a home base.

#[path = "../../server/tests/common/mod.rs"]
mod common;

use papyrus_core::{Library, Paper, Status};
use papyrus_server::{Options, Server};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A device: a library folder and settings of its own.
struct Device {
    dir: PathBuf,
}

impl Device {
    fn new(name: &str, home_base: &str) -> Device {
        let reader: Value = serde_json::from_slice(&std::fs::read(common::stand_in_reader()).unwrap()).unwrap();
        let dir = std::env::temp_dir().join(format!("papyrus-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = reader;
        config["home_base"] = json!(home_base);
        std::fs::write(dir.join("config.json"), config.to_string()).unwrap();
        Device { dir }
    }

    fn lib(&self) -> Library {
        Library::open(self.dir.join("lib")).unwrap()
    }

    fn run_with(&self, args: &[&str], input: &str) -> (i32, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_papyrus-cli"))
            .args(args)
            .env("PAPYRUS_HOME", self.dir.join("lib"))
            .env("PAPYRUS_CONFIG", self.dir.join("config.json"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        self.run_with(args, "")
    }

    /// Run with `--json`: standard output is one JSON value whatever happens.
    fn json(&self, args: &[&str]) -> (i32, Value) {
        let (code, out, err) = self.run(&[args, &["--json"]].concat());
        (code, serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}\n{out}\n{err}")))
    }

    fn ok(&self, args: &[&str]) -> Value {
        let (code, v) = self.json(args);
        assert_eq!(code, 0, "{args:?}: {v}");
        v
    }

    fn pdf(&self, name: &str, line: &str) -> String {
        let path = self.dir.join(name);
        std::fs::write(&path, common::pdf_saying(line)).unwrap();
        path.display().to_string()
    }
}

fn put(lib: &Library, key: &str, title: &str) {
    let id = lib.db.insert(&Paper { key: key.into(), title: title.into(), year: Some(2013), status: Status::Ready, ..Paper::default() }).unwrap();
    lib.db.reindex(id).unwrap();
    std::fs::write(lib.text_path(key), format!("<!-- page 1 -->\n\n{title}\n\n<!-- page 2 -->\n\nSeeds of {key} are\nextended.\n\nNothing here.")).unwrap();
}

fn serve(root: &Path) -> Server {
    common::stand_in_reader();
    Server::start(Options { root: root.to_path_buf(), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap()
}

#[test]
fn looking_things_up() {
    let d = Device::new("look", "");
    let lib = d.lib();
    put(&lib, "li2013aligning", "Aligning sequence reads");
    put(&lib, "smith1981", "Common subsequences");
    assert_eq!(d.ok(&["list"]).as_array().unwrap().len(), 2);
    assert_eq!(d.ok(&["list", "--year", "2014-2020"]), json!([]));
    assert_eq!(d.ok(&["list", "--status", "busy"]), json!([]));
    assert_eq!(d.ok(&["search", "aligning"])[0]["key"], "li2013aligning");
    let shown = d.ok(&["show", "[[li2013aligning]]", "smith1981"]);
    assert_eq!((&shown[0]["title"], &shown[1]["key"], &shown[0]["mark"]), (&json!("Aligning sequence reads"), &json!("smith1981"), &json!("to-read")));

    let text = d.ok(&["text", "li2013aligning", "--pages", "2"]);
    assert_eq!((&text["page_count"], &text["pages"][0]["page"]), (&json!(2), &json!(2)));
    let found = d.ok(&["text", "--find", "extended SEEDS"]);
    assert_eq!((found["passages"].as_array().unwrap().len(), &found["passages"][0]["page"], &found["more"]), (2, &json!(2), &json!(0)));
    assert_eq!(d.ok(&["text", "--find", "seeds", "--limit", "1"])["more"], 1);
    assert_eq!(d.ok(&["text", "smith1981", "--find", "li2013aligning"])["passages"], json!([]));

    let s = d.ok(&["status"]);
    assert_eq!((&s["papers"]["ready"], &s["home_base"]), (&json!(2), &Value::Null));
    // As people see it.
    let (code, out, _) = d.run(&["list"]);
    assert!(code == 0 && out.contains("Ready") && out.contains("smith1981"), "{out}");
}

#[test]
fn mistakes_are_told_apart() {
    let d = Device::new("mistakes", "");
    put(&d.lib(), "li2013aligning", "Aligning sequence reads");
    for (args, exit, code) in [
        (&["show", "nobody"][..], 3, "not_found"),
        (&["text", "li2013aligning", "--pages", "9"], 3, "not_found"),
        (&["tag", "delete", "nope", "--yes"], 3, "not_found"),
        (&["remove", "li2013aligning"], 2, "usage"),
        (&["add", "attention is all you need"], 2, "usage"),
        (&["reread", "li2013aligning", "opus", "enormous"], 2, "usage"),
        (&["queue", "pause"], 1, "failed"),
    ] {
        let (got, v) = d.json(args);
        assert_eq!((got, &v["error"]["code"]), (exit, &json!(code)), "{args:?}: {v}");
    }
    assert!(d.json(&["remove", "li2013aligning"]).1["error"]["message"].as_str().unwrap().contains("Aligning sequence reads"));
    assert_eq!(d.run(&["frobnicate"]).0, 2);
    assert_eq!(d.lib().db.paper_count().unwrap(), 1);
}

/// Organize a paper every way there is, and check what `show` says of it.
fn organize(d: &Device, key: &str) {
    d.ok(&["star", key]);
    d.ok(&["mark", key, "reading"]);
    d.ok(&["tag", "add", "Read Mapping", key]);
    d.ok(&["collection", "add", "Thesis", key]);
    d.ok(&["notes", key, "--set", "- first"]);
    assert_eq!(d.run_with(&["notes", key, "--append", "-"], "second\n").0, 0);
    d.ok(&["highlight", "add", key, "--page", "1", "--quote", "Seed and extend", "--comment", "why"]);
    let p = d.ok(&["show", key])[0].clone();
    assert_eq!((&p["starred"], &p["mark"], &p["collections"], &p["notes"]), (&json!(true), &json!("reading"), &json!(["Thesis"]), &json!("- first\n\nsecond")));
    assert!(p["tags"].as_array().unwrap().contains(&json!("read-mapping")), "{p}");
    let h = &p["highlights"][0];
    assert_eq!((&h["page"], &h["comment"]), (&json!(1), &json!("why")));

    d.ok(&["highlight", "comment", h["id"].as_str().unwrap(), "because"]);
    assert_eq!(d.ok(&["highlight", "list", key])[0]["comment"], "because");
    assert_eq!(d.json(&["highlight", "delete", h["id"].as_str().unwrap()]).0, 2);
    d.ok(&["highlight", "delete", h["id"].as_str().unwrap(), "--yes"]);
    d.ok(&["tag", "rename", "read-mapping", "mapping"]);
    assert_eq!(d.ok(&["list", "--tag", "mapping", "--starred", "--mark", "reading", "--collection", "Thesis"])[0]["key"], key);
    d.ok(&["tag", "remove", "mapping", key]);
    d.ok(&["unstar", key]);
    d.ok(&["collection", "rename", "Thesis", "Book"]);
    assert_eq!(d.ok(&["collections"]), json!([{ "name": "Book", "count": 1 }]));
    d.ok(&["collection", "remove", "Book", key]);
    d.ok(&["collection", "delete", "Book", "--yes"]);
    assert_eq!((d.ok(&["collections"]), d.ok(&["list", "--starred"])), (json!([]), json!([])));
}

#[test]
fn a_library_of_its_own() {
    let d = Device::new("alone", "");
    let pdf = d.pdf("a.pdf", "One");
    let added = d.ok(&["add", &pdf]);
    assert_eq!((&added[0]["outcome"], &added[0]["paper"]["status"]), (&json!("added"), &json!("ready")));
    let key = added[0]["paper"]["key"].as_str().unwrap().to_string();
    assert_eq!(d.ok(&["add", &pdf])[0]["outcome"], "already_here");
    organize(&d, &key);
    let answer = d.ok(&["ask", "which", "is", "fastest?"]);
    assert!(answer["answer"].as_str().unwrap().contains("BWA-MEM"));
    // Answers are kept, and gone on with.
    d.ok(&["ask", "and", "why?", "--follow-up", "1"]);
    let kept = d.ok(&["answers"]);
    let asked: Vec<&str> = kept[0]["turns"].as_array().unwrap().iter().map(|t| t["question"].as_str().unwrap()).collect();
    assert_eq!((kept.as_array().unwrap().len(), asked), (1, vec!["which is fastest?", "and why?"]));
    assert_eq!(kept[0]["file"], answer["file"]);
    d.ok(&["answers", "delete", "1", "--yes"]);
    assert_eq!(d.ok(&["answers"]), json!([]));
    // Words of the text alone find the paper too.
    std::fs::write(d.dir.join(format!("lib/text/{key}.md")), "Samples went to Lethbridge.").unwrap();
    let hit = d.ok(&["search", "lethbridge"]);
    assert_eq!((&hit[0]["key"], &hit[0]["in_full_text"]), (&json!(key), &json!(true)));
    d.ok(&["remove", &key, "--yes"]);
    assert_eq!(d.ok(&["search", "lethbridge"]), json!([]));
    assert_eq!(d.ok(&["list"]), json!([]));
}

#[test]
fn a_device_of_a_home_base() {
    let base = Device::new("base", "");
    let server = serve(&base.dir.join("lib"));
    let d = Device::new("device", &format!("http://{}", server.addr()));
    let pdf = d.pdf("a.pdf", "One");
    let added = d.ok(&["add", &pdf, "--wait", "--timeout", "60"]);
    assert_eq!((&added[0]["outcome"], &added[0]["paper"]["status"]), (&json!("added"), &json!("ready")), "{added}");
    let key = added[0]["paper"]["key"].as_str().unwrap().to_string();
    assert_eq!(d.ok(&["add", &pdf])[0]["outcome"], "already_here");
    assert!(Path::new(d.ok(&["pdf", &key])["pdf"].as_str().unwrap()).is_file());

    organize(&d, &key);
    let there = || base.lib().db.find_by_key(&key).unwrap();
    assert_eq!(there().unwrap().user_notes, "- first\n\nsecond");

    // An edit made there shows here only once asked for.
    base.ok(&["star", &key]);
    assert_eq!(d.ok(&["list", "--starred"]), json!([]));
    assert_eq!(d.ok(&["list", "--starred", "--sync"])[0]["key"], key);

    // A paused queue is not waited on.
    d.ok(&["queue", "pause"]);
    let second = d.pdf("b.pdf", "Two");
    let (code, v) = d.json(&["add", &second, "--wait"]);
    assert_eq!((code, &v[0]["paper"]["status"]), (5, &json!("queued")), "{v}");
    assert_eq!(d.ok(&["queue"])["waiting"].as_array().unwrap().len(), 1);
    let first_key = v[0]["paper"]["key"].as_str().unwrap().to_string();
    d.ok(&["queue", "resume"]);
    // The temporary key still names it after it is read.
    assert_eq!(d.ok(&["wait", &first_key, "--timeout", "60"])[0]["paper"]["status"], "ready");

    // A reading that is asked for again, and one that can't be.
    assert_eq!(d.ok(&["reread", &key, "--wait", "--timeout", "60"])[0]["paper"]["status"], "ready");
    let s = d.ok(&["status"]);
    assert_eq!((&s["home_base"]["reached"], &s["home_base"]["up_to_date"], &s["waiting_to_send"]), (&json!(true), &json!(true), &json!([])));

    let x = d.ok(&["compare", &key, &first_key, "--focus", "speed"]);
    assert!(x["file"].is_string(), "{x}");
    assert_eq!(d.ok(&["comparisons"])[0]["focus"], "speed");
    d.ok(&["comparisons", "delete", "1", "--yes"]);
    assert_eq!(d.ok(&["comparisons"]), json!([]));

    d.ok(&["remove", &key, "--yes"]);
    assert!(there().is_none());
}

#[test]
fn edits_wait_when_the_home_base_is_away() {
    // A port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let d = Device::new("away", &format!("http://127.0.0.1:{port}"));
    put(&d.lib(), "li2013aligning", "Aligning sequence reads");
    let (code, v) = d.json(&["star", "li2013aligning"]);
    assert_eq!((code, &v["error"]["code"]), (4, &json!("home_base_unreachable")));
    assert_eq!(d.ok(&["list", "--starred"])[0]["key"], "li2013aligning");
    assert_eq!(d.json(&["list", "--sync"]).0, 4);
    let s = d.ok(&["status"]);
    assert_eq!((&s["home_base"]["reached"], &s["waiting_to_send"]), (&json!(false), &json!(["Star li2013aligning"])));
}

/// Every command the guide for agents shows exists, with the options it shows.
#[test]
fn the_guide_shows_real_commands() {
    let d = Device::new("guide", "");
    let (code, guide, _) = d.run(&["skill"]);
    assert_eq!(code, 0);
    assert!(guide.starts_with("---\nname: papyrus\n"));
    let mut n = 0;
    for line in guide.lines().filter_map(|l| l.strip_prefix("papyrus-cli ")) {
        let line = line.split(" #").next().unwrap();
        let mut words: Vec<&str> = line.split_whitespace().take_while(|w| *w != "--").collect();
        let options: Vec<&str> = words.iter().copied().filter(|w| w.starts_with("--")).collect();
        let sub = ["add", "remove"].contains(words.get(1).unwrap_or(&"")) as usize;
        words.truncate(1 + sub);
        words.push("--help");
        let (code, help, err) = d.run(&words);
        assert_eq!(code, 0, "{line}: {err}");
        for o in options {
            assert!(help.contains(o), "`{line}`: no {o}");
        }
        n += 1;
    }
    assert!(n > 20, "{n}");
}
