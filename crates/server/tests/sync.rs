//! Devices syncing with a home base on this machine: two device libraries and the home base's,
//! each in a throwaway folder, with a stand-in reader.

use papyrus_core::homebase::HomeBase;
use papyrus_core::sync::Op;
use papyrus_core::library::content_hash;
use papyrus_core::{Library, Paper, ReadState, Status};
use papyrus_server::{Options, Server};
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod common;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("papyrus-sync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn paper(lib: &Library, key: &str) -> Option<Paper> {
    lib.db.find_by_key(key).unwrap()
}

#[test]
fn devices_stay_in_step_through_the_home_base() {
    common::stand_in_reader();
    let dir = folder("flow");
    let server = Server::start(Options { root: dir.join("home"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let home = HomeBase::new(&format!("http://{}", server.addr())).unwrap();
    let mac = Library::open(dir.join("mac")).unwrap();
    let phone = Library::open(dir.join("phone")).unwrap();

    // The phone sends a PDF; the home base reads it.
    let pdf_path = dir.join("bwa mem.pdf");
    std::fs::write(&pdf_path, common::pdf()).unwrap();
    let first_key = home.send_pdf(None, &pdf_path).unwrap();
    let home_lib = Library::open(dir.join("home")).unwrap();
    let mut key = first_key.clone();
    wait_for("the reading", || {
        home_lib.db.papers().unwrap().into_iter().any(|p| {
            key = p.key.clone();
            p.status == Status::Ready
        })
    });

    // The Mac syncs: the paper comes with its reading and its files.
    let r = mac.sync(&home).unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let p = paper(&mac, &key).expect("the paper reached the Mac");
    assert_eq!(p.status, Status::Ready);
    assert_eq!(p.summary.as_ref().unwrap().tldr, "Seed and extend alignment of short and long reads.");
    assert_eq!(content_hash(&std::fs::read(mac.root.join(p.pdf.as_ref().unwrap())).unwrap()), content_hash(&common::pdf()));
    assert!(mac.text_path(&key).is_file(), "and its extracted text");
    assert!(r.files >= 2, "{r:?}");
    let again = mac.sync(&home).unwrap();
    assert_eq!((again.received, again.files), (0, 0), "nothing new, nothing fetched again");

    // The phone is offline: its edits apply to its copy and wait in the outbox.
    phone.sync(&home).unwrap();
    let away = HomeBase::new("http://127.0.0.1:1").unwrap();
    phone.send(Op::Star { key: key.clone(), on: true }).unwrap();
    phone.send(Op::AddTag { key: key.clone(), tag: "to-cite".into() }).unwrap();
    phone.send(Op::AddHighlight { key: key.clone(), id: "phone-h1".into(), page: 0, quote: "Seed and extend".into(), comment: "core idea".into(), created_at: 0 }).unwrap();
    phone.send(Op::SetInCollection { key: key.clone(), collection: "Thesis".into(), inside: true }).unwrap();
    assert!(paper(&phone, &key).unwrap().starred, "the phone sees its own edit at once");
    assert!(phone.sync(&away).is_err());
    assert_eq!(phone.outbox().unwrap().len(), 4, "the edits wait");

    // Back online: they reach the home base, and from it the Mac.
    let r = phone.sync(&home).unwrap();
    assert_eq!(r.sent, 4);
    assert!(phone.outbox().unwrap().is_empty());
    mac.sync(&home).unwrap();
    let p = paper(&mac, &key).unwrap();
    assert!(p.starred);
    assert!(p.tags.contains(&"to-cite".to_string()));
    assert_eq!(p.collections, ["Thesis"]);
    let marks = mac.db.highlights_of(p.id).unwrap();
    assert_eq!((marks.len(), marks[0].uid.as_str(), marks[0].comment.as_str()), (1, "phone-h1", "core idea"));

    // The Mac edits the highlight and marks the paper read; the phone sees both.
    mac.send(Op::SetHighlightComment { id: "phone-h1".into(), comment: "the core idea".into() }).unwrap();
    mac.send(Op::SetReadState { key: key.clone(), state: ReadState::Read }).unwrap();
    mac.sync(&home).unwrap();
    phone.sync(&home).unwrap();
    let p = paper(&phone, &key).unwrap();
    assert_eq!(p.read_state, ReadState::Read);
    assert_eq!(phone.db.highlights_of(p.id).unwrap()[0].comment, "the core idea");

    // The phone asks for a new reading; it waits on the phone, and the home base does it.
    phone.send(Op::Reread { key: key.clone(), model: String::new(), effort: "high".into() }).unwrap();
    assert_eq!(paper(&phone, &key).unwrap().status, Status::Queued);
    phone.sync(&home).unwrap();
    wait_for("the second reading", || home_lib.db.summary_versions(home_lib.db.find_by_key(&key).unwrap().unwrap().id).unwrap().len() == 1);
    wait_for("the paper to be ready again", || home_lib.db.find_by_key(&key).unwrap().unwrap().status == Status::Ready);
    phone.sync(&home).unwrap();
    let p = paper(&phone, &key).unwrap();
    assert_eq!(p.status, Status::Ready);
    assert_eq!(p.summary.as_ref().unwrap().effort, "high");
    assert_eq!(phone.db.summary_versions(p.id).unwrap().len(), 1, "the earlier reading came too");

    // The Mac removes the paper while the phone, offline, still edits it.
    phone.send(Op::SetNotes { key: key.clone(), notes: "written offline".into() }).unwrap();
    mac.send(Op::RemovePaper { key: key.clone() }).unwrap();
    assert!(paper(&mac, &key).is_none());
    mac.sync(&home).unwrap();
    let r = phone.sync(&home).unwrap();
    assert_eq!(r.rejected.len(), 1, "the edit to a removed paper is reported, not stuck: {r:?}");
    assert!(phone.outbox().unwrap().is_empty());
    assert!(paper(&phone, &key).is_none(), "the removal reached the phone");
    assert!(!phone.text_path(&key).exists(), "with its files");

    // Collections and topics sync by name.
    mac.send(Op::AddFeed { query: "long read alignment".into(), sources: vec!["arxiv".into()] }).unwrap();
    mac.send(Op::RenameCollection { from: "Thesis".into(), to: "Chapter 2".into() }).unwrap();
    mac.sync(&home).unwrap();
    phone.sync(&home).unwrap();
    assert!(phone.db.feed_by_query("long read alignment").unwrap().is_some());
    let names: Vec<String> = phone.db.collections().unwrap().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["Chapter 2"]);

    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_device_new_to_a_home_base_gets_everything_and_keeps_its_own() {
    common::stand_in_reader();
    let dir = folder("first");
    let home = Library::open(dir.join("home")).unwrap();
    for k in ["a2020", "b2021"] {
        home.db.insert(&Paper { key: k.into(), title: format!("Paper {k}"), status: Status::Ready, ..Paper::default() }).unwrap();
    }
    let server = Server::start(Options { root: dir.join("home"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let hb = HomeBase::new(&format!("http://{}", server.addr())).unwrap();
    let device = Library::open(dir.join("device")).unwrap();
    device.db.insert(&Paper { key: "mine2019".into(), title: "Only here".into(), status: Status::Ready, ..Paper::default() }).unwrap();
    let r = device.sync(&hb).unwrap();
    assert_eq!(r.received, 2);
    assert_eq!(r.only_here, ["mine2019"], "reported, not removed");
    assert_eq!(device.db.papers().unwrap().len(), 3);
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
