//! Devices syncing with a home base on this machine: two device libraries and the home base's,
//! each in a throwaway folder, with a stand-in reader.

use papyrus_core::homebase::{HomeBase, HomeEvent, HomeState, follow};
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
        assert!(t.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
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
    phone.send_pdf(None, &pdf_path).unwrap();
    assert_eq!(phone.waiting_for_home().unwrap(), ["Add bwa mem.pdf"]);
    let r = phone.sync(&home).unwrap();
    let (asked, id, already) = r.added[0].clone();
    assert_eq!((asked.as_str(), already), ("bwa mem.pdf", false));
    let phone_id = id.expect("the new paper shows on the phone at once");
    assert!(!phone.has_waiting().unwrap());
    let home_lib = Library::open(dir.join("home")).unwrap();
    let mut key = String::new();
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

    // Reading gave the paper its real key; on the phone it is still the same paper.
    phone.sync(&home).unwrap();
    assert_eq!(phone.db.paper(phone_id).unwrap().key, key);
    assert_eq!(phone.db.papers().unwrap().len(), 1);

    // The phone is offline: its edits apply to its copy and wait in the outbox.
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
    phone.send(Op::SetNotes { key: key.clone(), notes: "written offline".into(), base: None }).unwrap();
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

fn add(lib: &Library, key: &str, doi: Option<&str>, title: &str) -> i64 {
    lib.db.insert(&Paper { key: key.into(), doi: doi.map(Into::into), title: title.into(), status: Status::Unread, ..Paper::default() }).unwrap()
}

fn keys(lib: &Library) -> Vec<String> {
    let mut v: Vec<String> = lib.db.papers().unwrap().into_iter().map(|p| p.key).collect();
    v.sort();
    v
}

#[test]
fn a_first_sync_joins_the_two_libraries() {
    common::stand_in_reader();
    let dir = folder("join");
    let home = Library::open(dir.join("home")).unwrap();
    add(&home, "love2014", Some("10.1186/s13059-014-0550-8"), "Moderated estimation of fold change");
    add(&home, "smith2020", None, "A study of something quite particular");
    let server = Server::start(Options { root: dir.join("home"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let hb = HomeBase::new(&format!("http://{}", server.addr())).unwrap();

    // The device has one of the same papers under another key, with notes, and another paper
    // whose key the home base uses for something else.
    let device = Library::open(dir.join("device")).unwrap();
    let love = add(&device, "deseq2", Some("10.1186/s13059-014-0550-8"), "Moderated estimation of fold change");
    device.db.set_user_notes(love, "written on the device").unwrap();
    device.db.set_starred(love, true).unwrap();
    let smith = add(&device, "smith2020", None, "An entirely different study by another Smith");
    std::fs::write(device.root.join("pdfs/smith2020.pdf"), common::pdf()).unwrap();
    device.db.update(&Paper { pdf: Some("pdfs/smith2020.pdf".into()), ..device.db.paper(smith).unwrap() }).unwrap();

    let r = device.sync(&hb).unwrap();
    assert!(r.errors.is_empty(), "{r:?}");
    assert_eq!(r.joined, 2);
    // Both libraries hold the same three papers; the device's kept their rows and its notes.
    assert_eq!(keys(&home).len(), 3);
    assert_eq!(keys(&home), keys(&device));
    let p = device.db.paper(love).unwrap();
    assert_eq!((p.key.as_str(), p.user_notes.as_str(), p.starred), ("love2014", "written on the device", true));
    assert_eq!(home.db.find_by_key("love2014").unwrap().unwrap().user_notes, "written on the device");
    let p = device.db.paper(smith).unwrap();
    assert_ne!(p.key, "smith2020");
    assert_eq!(p.title, "An entirely different study by another Smith");
    assert!(device.pdf_path(&p).is_some(), "its PDF moved with it");
    assert!(home.pdf_path(&home.db.find_by_key(&p.key).unwrap().unwrap()).is_some(), "and reached the home base");
    assert_eq!(device.db.find_by_key("smith2020").unwrap().unwrap().title, "A study of something quite particular");
    assert_eq!(device.sync(&hb).unwrap().joined, 0, "only the first time");

    // Papers imported on the device later are sent on; ones it can't take are said so.
    let new = add(&device, "imported2021", None, "Imported from a reference manager");
    device.send_papers(&[new]).unwrap();
    assert_eq!(device.sync(&hb).unwrap().joined, 1);
    assert!(home.db.find_by_key("imported2021").unwrap().is_some());

    // An edit made under a paper's former key still finds it.
    let mut p = home.db.find_by_key("imported2021").unwrap().unwrap();
    p.key = "doe2021".into();
    home.db.update(&p).unwrap();
    device.send(Op::Star { key: "imported2021".into(), on: true }).unwrap();
    let r = device.sync(&hb).unwrap();
    assert!(r.rejected.is_empty(), "{r:?}");
    assert_eq!(device.db.paper(new).unwrap().key, "doe2021");
    assert!(device.db.paper(new).unwrap().starred);

    // The home base's own library is no device of it.
    let err = home.sync(&hb).unwrap_err().to_string();
    assert!(err.contains("own library"), "{err}");

    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The loop an app runs: it syncs by itself, shows the home base's queue, and says when the
/// home base is away.
#[test]
fn a_phone_fetches_files_as_they_are_opened() {
    common::stand_in_reader();
    let dir = folder("some-files");
    let server = Server::start(Options { root: dir.join("home"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let base = Library::open(dir.join("home")).unwrap();
    for (key, state) in [("read2001", ReadState::Read), ("reading2002", ReadState::Reading)] {
        let rel = format!("pdfs/{key}.pdf");
        std::fs::write(base.root.join(&rel), common::pdf()).unwrap();
        std::fs::write(base.text_path(key), "The text.").unwrap();
        base.db.insert(&Paper { key: key.into(), title: key.into(), pdf: Some(rel), read_state: state, status: Status::Ready, ..Paper::default() }).unwrap();
    }
    let mut phone = Library::open(dir.join("phone")).unwrap();
    phone.config.home_base = format!("http://{}", server.addr());
    phone.config.keep_files = "some".into();
    let r = phone.sync(&phone.home_base().unwrap()).unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let pdf = |key: &str| phone.root.join(format!("pdfs/{key}.pdf"));
    assert!(pdf("reading2002").is_file(), "being read: at hand");
    assert!(!pdf("read2001").is_file(), "read already: left on the home base");
    assert!(phone.text_path("read2001").is_file(), "its text is here");

    let id = paper(&phone, "read2001").unwrap().id;
    assert!(phone.files_away(id).unwrap());
    phone.fetch_paper(id).unwrap();
    assert!(pdf("read2001").is_file() && !phone.files_away(id).unwrap());
}

#[test]
fn following_a_home_base() {
    let config = common::stand_in_reader();
    let dir = folder("follow");
    let server = Server::start(Options { root: dir.join("home"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    // Only this test reads `home_base`: the others name their home base themselves.
    let mut c = papyrus_core::Config::load();
    c.home_base = format!("http://{}", server.addr());
    c.save().unwrap();
    assert!(config.is_file());

    let root = dir.join("device");
    let device = Library::open(&root).unwrap();
    let (wake, woken) = std::sync::mpsc::channel();
    let (tx, events) = std::sync::mpsc::channel();
    let loops = std::thread::spawn({
        let root = root.clone();
        move || {
            follow(&root, &woken, &mut |e| {
                let _ = tx.send(e);
            })
        }
    });
    let mut state = HomeState::default();
    let mut read = 0;
    let mut look = |what: &str, ok: &mut dyn FnMut(&HomeState) -> bool| {
        let t = Instant::now();
        loop {
            match events.recv_timeout(Duration::from_secs(20).saturating_sub(t.elapsed())) {
                Ok(HomeEvent::State(s)) => {
                    read = read.max(s.queue.done.len());
                    state = *s;
                    if !state.syncing && ok(&state) {
                        return state.clone();
                    }
                }
                Ok(HomeEvent::Synced(r)) => assert!(r.errors.is_empty() && r.rejected.is_empty(), "{r:?}"),
                Err(_) => panic!("timed out waiting for {what}: {state:?}"),
            }
        }
    };
    let s = look("the first sync", &mut |s| s.synced_at > 0);
    assert!(s.reached && s.error.is_none());
    assert_eq!((s.status.harness.as_str(), s.status.effort.as_str()), ("claude", "medium"));

    std::fs::write(dir.join("bwa mem.pdf"), common::pdf()).unwrap();
    device.send_input(&dir.join("bwa mem.pdf").display().to_string()).unwrap();
    wake.send(()).unwrap();
    let s = look("the reading", &mut |s| s.queue.done.len() == 1);
    assert!(s.waiting.is_empty());
    look("the digest", &mut |_| device.db.papers().unwrap().iter().any(|p| p.status == Status::Ready));

    // Which files are kept can change while it runs.
    let base = Library::open(dir.join("home")).unwrap();
    let mut bring = |key: &str, keep: &str| {
        c.keep_files = keep.into();
        c.save().unwrap();
        let rel = format!("pdfs/{key}.pdf");
        std::fs::write(base.root.join(&rel), common::pdf_saying(key)).unwrap();
        base.db.insert(&Paper { key: key.into(), title: key.into(), pdf: Some(rel.clone()), read_state: ReadState::Read, status: Status::Ready, ..Paper::default() }).unwrap();
        wake.send(()).unwrap();
        look(key, &mut |_| paper(&device, key).is_some());
        root.join(rel).is_file()
    };
    assert!(!bring("left2001", "some"), "a phone leaves the PDF of a paper read already");
    assert!(bring("kept2002", "all"), "until it is to keep them all");

    // The settings now name a home base that isn't there.
    c.home_base = "http://127.0.0.1:1".into();
    c.save().unwrap();
    device.send(Op::AddPaper { input: "10.1000/xyz".into() }).unwrap();
    wake.send(()).unwrap();
    let s = look("the home base to be missed", &mut |s| s.error.is_some());
    assert!(!s.reached);
    assert_eq!(s.waiting, ["Add 10.1000/xyz"]);

    server.stop();
    drop(wake);
    loops.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pdf_the_home_base_does_not_keep_goes_back_to_the_inbox() {
    common::stand_in_reader();
    let dir = folder("refused");
    let server = Server::start(Options { root: dir.join("home"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let home = HomeBase::new(&format!("http://{}", server.addr())).unwrap();
    let home_lib = Library::open(dir.join("home")).unwrap();
    std::fs::write(home_lib.root.join("pdfs/doe2024.pdf"), common::pdf()).unwrap();
    home_lib.db.insert(&Paper { key: "doe2024".into(), title: "The article".into(), doi: Some("10.1234/abc.5".into()), pdf: Some("pdfs/doe2024.pdf".into()), status: Status::Ready, ..Paper::default() }).unwrap();

    let mac = Library::open(dir.join("mac")).unwrap();
    let supplement = mac.inbox().join("supplement.pdf");
    let bytes = common::pdf_saying("Supplementary tables. doi:10.1234/abc.5");
    std::fs::write(&supplement, &bytes).unwrap();
    std::fs::File::options().write(true).open(&supplement).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(60)).unwrap();
    assert_eq!(mac.send_folder(&mac.inbox(), true).unwrap(), (1, vec![]));
    let r = mac.sync(&home).unwrap();
    assert!(r.rejected.len() == 1 && r.rejected[0].contains("The article"), "{r:?}");
    assert_eq!(std::fs::read(&supplement).unwrap(), bytes);
    assert_eq!(mac.send_folder(&mac.inbox(), true).unwrap(), (0, vec![]), "and is not sent again");

    // A targeted attachment can race with another device filling the same slot.
    let other = dir.join("other.pdf");
    std::fs::write(&other, common::pdf_saying("Other article")).unwrap();
    mac.send_pdf(Some("doe2024"), &other).unwrap();
    let r = mac.sync(&home).unwrap();
    assert_eq!(r.rejected.len(), 1, "{r:?}");
    assert_eq!(std::fs::read(mac.inbox().join("other.pdf")).unwrap(), std::fs::read(other).unwrap());
    assert_eq!(std::fs::read(home_lib.root.join("pdfs/doe2024.pdf")).unwrap(), common::pdf());
    assert!(!mac.has_waiting().unwrap());
    server.stop();
}

fn serve(root: PathBuf) -> (Server, HomeBase) {
    common::stand_in_reader();
    let server = Server::start(Options { root, address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let home = HomeBase::new(&format!("http://{}", server.addr())).unwrap();
    (server, home)
}

/// Run SQL on a library behind Papyrus's back.
fn sql(root: &std::path::Path, q: &str) {
    assert!(std::process::Command::new("sqlite3").arg(root.join(".papyrus/library.db")).arg(q).status().unwrap().success());
}

#[test]
fn edits_wait_out_a_passing_problem_in_order() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("later");
    let base = Library::open(dir.join("home")).unwrap();
    add(&base, "k2020", None, "A study of something quite particular");
    let (server, home) = serve(dir.join("home"));
    let phone = Library::open(dir.join("phone")).unwrap();
    phone.sync(&home).unwrap();
    phone.send(Op::Star { key: "gone2020".into(), on: true }).unwrap_err();
    phone.send(Op::SetNotes { key: "k2020".into(), notes: "an hour of thinking".into(), base: None }).unwrap();
    phone.send(Op::Star { key: "k2020".into(), on: true }).unwrap();

    // The home base can't write its notes for now.
    let notes = base.note_path("k2020").parent().unwrap().to_path_buf();
    let _ = std::fs::remove_file(base.note_path("k2020"));
    let allow = |mode| std::fs::set_permissions(&notes, std::fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    let r = phone.sync(&home);
    allow(0o755);
    let r = r.unwrap();
    assert!(r.rejected.is_empty() && r.errors.len() == 1 && r.errors[0].contains("again later"), "{r:?}");
    assert_eq!(phone.outbox().unwrap().len(), 2, "it and what follows wait");
    assert_eq!(paper(&phone, "k2020").unwrap().user_notes, "an hour of thinking");

    let r = phone.sync(&home).unwrap();
    assert_eq!((r.sent, r.errors.len()), (2, 0), "{r:?}");
    let p = paper(&base, "k2020").unwrap();
    assert_eq!((p.user_notes.as_str(), p.starred), ("an hour of thinking", true));
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_edit_the_home_base_is_too_old_for_waits_and_holds_up_nothing() {
    let dir = folder("unknown");
    let base = Library::open(dir.join("home")).unwrap();
    add(&base, "k2020", None, "A study of something quite particular");
    let (server, home) = serve(dir.join("home"));
    let phone = Library::open(dir.join("phone")).unwrap();
    phone.sync(&home).unwrap();
    phone.db.outbox_push(r#"{"op":"from_the_future","key":"k2020"}"#).unwrap();
    phone.send(Op::Star { key: "k2020".into(), on: true }).unwrap();
    let r = phone.sync(&home).unwrap();
    assert!(r.sent == 1 && r.rejected.is_empty() && r.errors.len() == 1 && r.errors[0].contains("too old"), "{r:?}");
    assert!(paper(&base, "k2020").unwrap().starred, "the edit after it was made");
    assert_eq!(phone.db.outbox().unwrap().len(), 1, "it is kept");
    assert!(!phone.has_waiting().unwrap(), "and not sent over and over");
    assert!(phone.sync(&home).unwrap().errors.is_empty());
    phone.send(Op::Star { key: "k2020".into(), on: false }).unwrap();
    assert!(phone.has_waiting().unwrap());
    phone.sync(&home).unwrap();
    assert!(!paper(&base, "k2020").unwrap().starred);

    // The home base starts again, updated perhaps: it is asked once more.
    server.stop();
    let (server, home) = serve(dir.join("home"));
    phone.status_of(&home).unwrap();
    assert!(phone.has_waiting().unwrap());
    assert_eq!(phone.sync(&home).unwrap().errors.len(), 1);
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn waiting_edits_follow_their_paper_when_joining_renames_it() {
    let dir = folder("readdress");
    let base = Library::open(dir.join("home")).unwrap();
    add(&base, "smith2020", None, "A study of something quite particular");
    add(&base, "old2001", None, "Not to be removed by a stranger's edit");
    let (server, home) = serve(dir.join("home"));
    let mac = Library::open(dir.join("mac")).unwrap();
    let mine = add(&mac, "smith2020", None, "An entirely different study by another Smith");
    let gone = add(&mac, "old2001", None, "Removed before this device had a home base");
    mac.send(Op::SetNotes { key: "smith2020".into(), notes: "about mine".into(), base: None }).unwrap();
    mac.send(Op::AddTag { key: "smith2020".into(), tag: "to-cite".into() }).unwrap();
    mac.send(Op::RemovePaper { key: "old2001".into() }).unwrap();
    assert!(mac.db.paper(gone).is_err());
    let pdf = dir.join("mine.pdf");
    std::fs::write(&pdf, common::pdf()).unwrap();
    mac.send_pdf(Some("smith2020"), &pdf).unwrap();

    let r = mac.sync(&home).unwrap();
    assert!(r.rejected.is_empty() && r.errors.is_empty(), "{r:?}");
    let theirs = paper(&base, "smith2020").unwrap();
    assert_eq!((theirs.user_notes.as_str(), theirs.tags.len(), &theirs.pdf), ("", 0, &None), "the home base's own paper is as it was");
    let p = mac.db.paper(mine).unwrap();
    assert_ne!(p.key, "smith2020");
    let there = base.db.find_by_any_key(&p.key).unwrap().unwrap();
    assert_eq!((there.user_notes.as_str(), there.tags.contains(&"to-cite".to_string()), there.pdf.is_some()), ("about mine", true, true));
    assert!(paper(&base, "old2001").is_some() && paper(&mac, "old2001").is_some());
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Copy a library's folder, as a backup does.
fn copy(from: &std::path::Path, to: &std::path::Path) {
    let _ = std::fs::remove_dir_all(to);
    assert!(std::process::Command::new("cp").arg("-R").arg(from).arg(to).status().unwrap().success());
}

#[test]
fn a_home_base_put_back_from_a_backup_gets_what_it_lost_from_its_devices() {
    let dir = folder("restored");
    let (root, backup) = (dir.join("home"), dir.join("backup"));
    let base = Library::open(&root).unwrap();
    add(&base, "k2020", None, "T");
    let (server, home) = serve(root.clone());
    let mac = Library::open(dir.join("mac")).unwrap();
    mac.sync(&home).unwrap();
    server.stop();
    drop(base);
    copy(&root, &backup);

    // More happens than the backup knows, and the device sees it.
    let (server, home) = serve(root.clone());
    let base = Library::open(&root).unwrap();
    add(&base, "l2021", None, "Added after the backup was made");
    mac.send(Op::SetNotes { key: "k2020".into(), notes: "written after the backup".into(), base: None }).unwrap();
    mac.sync(&home).unwrap();
    assert!(paper(&mac, "l2021").is_some());
    server.stop();
    drop(base);
    copy(&backup, &root);

    // Put back, and changed since by so much that its log is longer than the device's mark.
    let base = Library::open(&root).unwrap();
    let (server, home) = serve(root.clone());
    for n in 0..30 {
        base.db.set_starred(1, n % 2 == 0).unwrap();
    }
    add(&base, "m2022", None, "Added after the backup was put back");
    mac.send(Op::AddTag { key: "l2021".into(), tag: "to-cite".into() }).unwrap();
    let r = mac.sync(&home).unwrap();
    assert!(r.went_back && r.errors.is_empty() && r.rejected.is_empty(), "{r:?}");
    assert_eq!(keys(&mac), ["k2020", "l2021", "m2022"]);
    assert_eq!(keys(&base), ["k2020", "l2021", "m2022"]);
    assert_eq!(paper(&base, "k2020").unwrap().user_notes, "written after the backup");
    assert_eq!(paper(&base, "l2021").unwrap().tags, ["to-cite"]);
    let r = mac.sync(&home).unwrap();
    assert!(!r.went_back && r.received == 0, "once: {r:?}");

    // An ordinary restart is no such thing.
    server.stop();
    let (server, home) = serve(root.clone());
    assert!(!mac.sync(&home).unwrap().went_back);
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn papers_the_home_base_could_not_take_are_sent_again() {
    let dir = folder("again");
    let base = Library::open(dir.join("home")).unwrap();
    let (server, home) = serve(dir.join("home"));
    let mac = Library::open(dir.join("mac")).unwrap();
    let mine = add(&mac, "k2020", Some("10.1000/k"), "Mine");
    mac.db.set_user_notes(mine, "notes").unwrap();
    sql(&dir.join("home"), "CREATE TRIGGER full BEFORE INSERT ON papers BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END");
    let r = mac.sync(&home).unwrap();
    assert!(r.joined == 0 && r.errors.len() == 1, "{r:?}");
    sql(&dir.join("home"), "DROP TRIGGER full");

    // Before it goes again, another paper takes its key there, and this device stars its own.
    mac.db.set_meta("papers_retry_at", &i64::MAX.to_string()).unwrap();
    assert!(!mac.has_waiting().unwrap(), "it waits a while");
    let other = add(&base, "k2020", None, "Somebody else's paper");
    mac.send(Op::Star { key: "k2020".into(), on: true }).unwrap();
    let r = mac.sync_waiting(&home).unwrap();
    assert!(r.rejected.is_empty(), "{r:?}");
    assert_eq!(mac.db.paper(mine).unwrap().user_notes, "notes", "it is not written over");
    assert_eq!(paper(&mac, "k2020").unwrap().title, "Somebody else's paper");
    base.remove(other).unwrap();

    let r = mac.sync(&home).unwrap();
    assert_eq!((r.joined, r.errors.len()), (1, 0), "{r:?}");
    let p = mac.db.paper(mine).unwrap();
    let there = paper(&base, &p.key).unwrap();
    assert_eq!((there.title.as_str(), there.user_notes.as_str(), there.starred), ("Mine", "notes", true));
    assert_eq!((keys(&mac), mac.sync(&home).unwrap().joined), (keys(&base), 0));
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leaving_a_home_base_keeps_what_waited_for_it() {
    let dir = folder("leave");
    let mac = Library::open(dir.join("mac")).unwrap();
    let id = add(&mac, "k2020", None, "Mine");
    let pdf = dir.join("new paper.pdf");
    std::fs::write(&pdf, common::pdf()).unwrap();
    mac.send_pdf(None, &pdf).unwrap();
    let own = dir.join("own.pdf");
    std::fs::write(&own, common::pdf_saying("The paper's own PDF")).unwrap();
    mac.send_pdf(Some("k2020"), &own).unwrap();
    mac.send(Op::AddPaper { input: "10.1000/xyz".into() }).unwrap();
    mac.send(Op::AddPaper { input: "no such thing".into() }).unwrap();
    mac.send(Op::Star { key: "k2020".into(), on: true }).unwrap();

    let (read, errors) = mac.leave_home_base().unwrap();
    assert_eq!((read.len(), errors.len()), (3, 1), "{errors:?}");
    assert!(errors[0].contains("no such thing"));
    let p = mac.db.paper(id).unwrap();
    assert!(p.starred && mac.holds(id, &own).unwrap());
    assert!(mac.db.find_by_doi("10.1000/xyz").unwrap().is_some());
    assert!(mac.db.papers().unwrap().iter().any(|p| mac.holds(p.id, &pdf).unwrap()));
    assert!(mac.waiting_for_home().unwrap().is_empty() && !mac.has_waiting().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn figures_survive_joining_a_home_base() {
    let dir = folder("figures");
    let (server, home) = serve(dir.join("home"));
    let base = Library::open(dir.join("home")).unwrap();
    let mac = Library::open(dir.join("mac")).unwrap();
    std::fs::write(mac.root.join("pdfs/k2020.pdf"), common::pdf()).unwrap();
    let id = mac.db.insert(&Paper { key: "k2020".into(), title: "A study of something quite particular".into(), pdf: Some("pdfs/k2020.pdf".into()), status: Status::Ready, ..Paper::default() }).unwrap();
    let figures = mac.figures_dir("k2020");
    std::fs::create_dir_all(&figures).unwrap();
    std::fs::write(figures.join("fig1.png"), "a picture").unwrap();

    // Whether or not the home base has looked for the figures by the time this sync ends, the
    // device never has fewer than it.
    let r = mac.sync(&home).unwrap();
    assert!(r.joined == 1 && r.errors.is_empty(), "{r:?}");
    let index = |lib: &Library| lib.figures_dir("k2020").join("figures.json");
    assert!(figures.join("fig1.png").is_file() || index(&mac).is_file());
    wait_for("the home base to find the figures", || index(&base).is_file());
    wait_for("them to reach the device", || {
        mac.sync(&home).unwrap();
        index(&mac).is_file()
    });
    assert!(!figures.join("fig1.png").exists(), "the home base's are the ones that count, once it has them");
    assert_eq!(mac.db.paper(id).unwrap().key, "k2020");

    // Found once: nothing changes after that.
    assert_eq!(base.cut_missing_figures().unwrap(), 0);
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_backup_is_a_library_that_can_be_put_back() {
    use papyrus_core::backup::{age, back_up, backups};
    let dir = folder("backup");
    let (root, kept) = (dir.join("home"), dir.join("backups"));
    let base = Library::open(&root).unwrap();
    std::fs::write(base.root.join("pdfs/k2020.pdf"), common::pdf()).unwrap();
    std::fs::write(base.text_path("k2020"), "The text.").unwrap();
    std::fs::write(base.root.join("comparisons/k vs l, 100% & more.md"), "Compared.").unwrap();
    let id = base.db.insert(&Paper { key: "k2020".into(), title: "A study of something quite particular".into(), pdf: Some("pdfs/k2020.pdf".into()), status: Status::Ready, ..Paper::default() }).unwrap();
    base.db.set_user_notes(id, "before").unwrap();
    let (server, home) = serve(root.clone());
    wait_for("the figures", || base.figures_dir("k2020").join("figures.json").is_file());
    assert!(age(&kept).is_none());

    let first = back_up(&home, &kept, 2).unwrap();
    assert_eq!((first.papers, first.fetched), (1, first.files), "{first:?}");
    assert!(age(&kept).unwrap() < Duration::from_secs(60));
    assert!(!root.join(".papyrus/uploads").read_dir().is_ok_and(|mut d| d.next().is_some()), "nothing is left on the home base");

    // A mistake on the home base reaches the next backup, not the one before; only what changed
    // is fetched.
    base.db.set_user_notes(id, "after").unwrap();
    std::fs::write(base.text_path("k2020"), "Other text.").unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let second = back_up(&home, &kept, 2).unwrap();
    assert_eq!((second.files, second.fetched), (first.files, 1), "{second:?}");
    let read = |b: &std::path::Path, rel: &str| std::fs::read_to_string(b.join(rel)).unwrap();
    assert_eq!((read(&first.folder, "text/k2020.md"), read(&second.folder, "text/k2020.md")), ("The text.".into(), "Other text.".into()));
    assert_eq!(read(&second.folder, "comparisons/k vs l, 100% & more.md"), "Compared.");

    // Only the newest are kept, and nothing that isn't a backup is touched.
    std::fs::create_dir(kept.join("mine")).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let third = back_up(&home, &kept, 2).unwrap();
    assert_eq!((third.removed, third.fetched), (1, 0));
    assert_eq!(backups(&kept), [second.folder.clone(), third.folder]);
    assert!(kept.join("mine").is_dir());
    server.stop();

    // Unreachable: an error, and the backups there stay as they are.
    assert!(back_up(&home, &kept, 1).is_err());
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 3);

    // Put back, it is the library it was.
    drop(base);
    copy(&second.folder, &root);
    let base = Library::open(&root).unwrap();
    let p = paper(&base, "k2020").unwrap();
    assert_eq!(p.user_notes, "after");
    assert_eq!(std::fs::read(base.pdf_path(&p).unwrap()).unwrap(), common::pdf());
    let (server, home) = serve(root.clone());
    let mac = Library::open(dir.join("mac")).unwrap();
    assert!(mac.sync(&home).unwrap().errors.is_empty());
    assert_eq!(paper(&mac, "k2020").unwrap().user_notes, "after");
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A home base whose answers get lost: requests to `path` go through, and the connection closes
/// before the answer, while `losing` is set.
fn losing_answers(server: &Server, path: &'static str, losing: std::sync::Arc<std::sync::atomic::AtomicBool>) -> HomeBase {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    let to = server.addr();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let home = HomeBase::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    std::thread::spawn(move || {
        for from in listener.incoming() {
            let (mut from, mut on) = (from.unwrap(), TcpStream::connect(to).unwrap());
            let losing = losing.clone();
            std::thread::spawn(move || {
                let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let (mut up, mut there, marked) = (from.try_clone().unwrap(), on.try_clone().unwrap(), lost.clone());
                std::thread::spawn(move || {
                    let mut buf = [0; 65536];
                    while let Ok(n @ 1..) = up.read(&mut buf) {
                        if String::from_utf8_lossy(&buf[..n]).lines().next().is_some_and(|l| l.contains(path)) && losing.load(std::sync::atomic::Ordering::SeqCst) {
                            marked.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        if there.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                });
                let mut buf = [0; 65536];
                while let Ok(n @ 1..) = on.read(&mut buf) {
                    if lost.load(std::sync::atomic::Ordering::SeqCst) || from.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = from.shutdown(Shutdown::Both);
                let _ = on.shutdown(Shutdown::Both);
            });
        }
    });
    home
}

#[test]
fn edits_whose_answer_was_lost_are_not_made_twice() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = folder("lost");
    let base = Library::open(dir.join("home")).unwrap();
    add(&base, "k2020", None, "A study of something quite particular");
    let (server, home) = serve(dir.join("home"));
    let losing = std::sync::Arc::new(AtomicBool::new(false));
    let shaky = losing_answers(&server, "/v1/ops", losing.clone());
    let (mac, phone) = (Library::open(dir.join("mac")).unwrap(), Library::open(dir.join("phone")).unwrap());
    mac.sync(&home).unwrap();
    phone.sync(&shaky).unwrap();

    phone.send(Op::Star { key: "k2020".into(), on: true }).unwrap();
    phone.send(Op::RemoveTag { key: "gone2020".into(), tag: "x".into() }).unwrap_err();
    losing.store(true, Ordering::SeqCst);
    phone.sync(&shaky).unwrap_err();
    assert!(paper(&base, "k2020").unwrap().starred, "it was made");
    assert_eq!(phone.outbox().unwrap().len(), 1, "but the phone doesn't know");

    // The Mac's newer edit stands when the phone sends its own again.
    mac.sync(&home).unwrap();
    mac.send(Op::Star { key: "k2020".into(), on: false }).unwrap();
    mac.sync(&home).unwrap();
    losing.store(false, Ordering::SeqCst);
    let r = phone.sync(&shaky).unwrap();
    assert_eq!((r.sent, phone.outbox().unwrap().len()), (1, 0), "{r:?}");
    assert!(!paper(&base, "k2020").unwrap().starred && !paper(&phone, "k2020").unwrap().starred);
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pdf_whose_answer_was_lost_is_not_read_twice() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = folder("lost-pdf");
    let base = Library::open(dir.join("home")).unwrap();
    let id = add(&base, "k2020", None, "A study of something quite particular");
    let (server, home) = serve(dir.join("home"));
    let losing = std::sync::Arc::new(AtomicBool::new(false));
    let shaky = losing_answers(&server, "/v1/pdfs/", losing.clone());
    let phone = Library::open(dir.join("phone")).unwrap();
    phone.sync(&home).unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, common::pdf()).unwrap();
    phone.send_pdf(Some("k2020"), &pdf).unwrap();
    losing.store(true, Ordering::SeqCst);
    phone.sync(&shaky).unwrap_err();
    wait_for("the reading", || base.db.paper(id).unwrap().status == Status::Ready);
    losing.store(false, Ordering::SeqCst);
    phone.sync(&shaky).unwrap();
    assert!(!phone.has_waiting().unwrap());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(home.queue().unwrap().done.len(), 1, "read once");
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notes_edited_on_two_devices_keep_both_edits() {
    let dir = folder("notes");
    let base = Library::open(dir.join("home")).unwrap();
    let id = add(&base, "k2020", None, "A study of something quite particular");
    base.db.set_user_notes(id, "Aims\nMethods").unwrap();
    let (server, home) = serve(dir.join("home"));
    let (mac, phone) = (Library::open(dir.join("mac")).unwrap(), Library::open(dir.join("phone")).unwrap());
    mac.sync(&home).unwrap();
    phone.sync(&home).unwrap();
    let write = |lib: &Library, from: &str, to: &str| lib.send(Op::SetNotes { key: "k2020".into(), notes: to.into(), base: Some(from.into()) }).unwrap();
    let notes = |lib: &Library| paper(lib, "k2020").unwrap().user_notes;

    // The phone, offline, edits twice; the Mac's edits get there first.
    write(&phone, "Aims\nMethods", "Aims\nMethods\nread on the");
    write(&phone, "Aims\nMethods\nread on the", "Aims\nMethods\nread on the train");
    write(&mac, "Aims\nMethods", "Aims: aligners\nMethods");
    mac.sync(&home).unwrap();
    let r = phone.sync(&home).unwrap();
    assert!(r.kept_both.is_empty() && r.rejected.is_empty(), "{r:?}");
    mac.sync(&home).unwrap();
    for lib in [&base, &mac, &phone] {
        assert_eq!(notes(lib), "Aims: aligners\nMethods\nread on the train");
    }

    // The same line: both stay, and the device says so.
    let now = notes(&mac);
    write(&mac, &now, &now.replace("train", "bus"));
    write(&phone, &now, &now.replace("train", "plane"));
    mac.sync(&home).unwrap();
    let r = phone.sync(&home).unwrap();
    assert_eq!(r.kept_both.len(), 1, "{r:?}");
    mac.sync(&home).unwrap();
    for lib in [&base, &mac, &phone] {
        assert_eq!(notes(lib), "Aims: aligners\nMethods\nread on the bus\nread on the plane");
    }
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_comparison_deleted_on_a_device_goes_from_the_home_base_too() {
    let dir = folder("comparisons");
    let base = Library::open(dir.join("home")).unwrap();
    add(&base, "k2020", None, "A study of something quite particular");
    add(&base, "l2021", None, "Another study of something else");
    let (server, home) = serve(dir.join("home"));
    let mac = Library::open(dir.join("mac")).unwrap();
    mac.sync(&home).unwrap();
    for lib in [&base, &mac] {
        let papers = [paper(lib, "k2020").unwrap(), paper(lib, "l2021").unwrap()];
        // The home base has one more, so the same comparison has another file name there.
        if lib.root == base.root {
            lib.save_comparison(&papers, "data", "Asked on the phone.").unwrap();
        }
        lib.save_comparison(&papers, "", "Asked on the Mac.").unwrap();
    }

    mac.send(Op::DeleteComparison { papers: vec!["k2020".into(), "l2021".into()], focus: String::new() }).unwrap();
    assert!(mac.comparisons().is_empty());
    assert_eq!(mac.waiting_for_home().unwrap(), ["Delete the comparison of 2 papers"]);
    let r = mac.sync(&home).unwrap();
    assert!(r.rejected.is_empty(), "{r:?}");
    assert_eq!(base.comparisons().iter().map(|c| c.focus.as_str()).collect::<Vec<_>>(), ["data"]);
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
