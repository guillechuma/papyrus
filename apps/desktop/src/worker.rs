//! Everything slow or touching disk runs off the UI thread.
//!
//! - The **store** thread owns a `Library` and applies quick edits (tags, stars, collections),
//!   runs searches, and sends personal edits or a fresh [`Snapshot`] for broader changes.
//! - The **pipeline** thread processes papers one at a time (fetch → read → summarize).
//! - Each question, comparison, reference lookup and feed check runs on its own thread.
//! - The **watch** thread adds PDFs that appear in the library's inbox (and removes them from
//!   it) or in the person's watch folder (which it only copies from).
//! - The **home** thread keeps this copy in step with the home base, when one is set. Then
//!   nothing is read here: commands go to the home base as edits and requests (`crate::home`).
//!
//! Every answer arrives as an [`Ev`] and wakes the window.

pub use crate::snapshot::{FeedQuery, Snapshot};
use crate::snapshot::FeedPage;
use papyrus_core::answers::{Turn, follow_up};
use papyrus_core::{Config, Library, Paper, ReadState, Reference, Status, SummaryVersion};
use papyrus_core::homebase::{HomeEvent, HomeState, SyncReport};
use papyrus_core::sync::Op;
use std::sync::Arc;
use crate::queue::{Event as PipelineEvent, Job, Queue, settle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

pub enum Cmd {
    Add(Vec<String>),
    Retry(i64),
    AttachPdf(i64, PathBuf),
    Delete(Vec<i64>),
    Star(i64, bool),
    AddTag(i64, String),
    RemoveTag(i64, String),
    RenameTag(String, String),
    DeleteTag(String),
    /// Create a collection, optionally putting a paper in it.
    NewCollection(String, Option<i64>),
    SetInCollection(i64, i64, bool),
    DeleteCollection(i64),
    /// (paper, notes, the notes they were typed over)
    SaveNotes(i64, String, String),
    Search(u64, String),
    /// (generation, words) Look for a paper to add, by title or author.
    Find(u64, String),
    /// A question, what was said before it, and the saved conversation it goes on with.
    Ask(u64, String, Vec<Turn>, Option<PathBuf>),
    DeleteAnswer(PathBuf),
    SaveConfig(Config),
    Refresh,
    SetReadState(i64, ReadState),
    /// Read again from the saved text, with this model and effort.
    Reread(i64, String, String),
    /// Bring back an earlier reading: (version, paper).
    RestoreSummary(i64, i64),
    LoadHistory(i64),
    /// A paper's references; `true` fetches them again.
    LoadRefs(i64, bool),
    /// A paper's figures (found again with `true`).
    LoadFigures(i64, bool),
    /// The person is opening a paper's PDF: fetch its files from the home base if they aren't
    /// here, and count them as in use.
    OpenFiles(i64),
    /// Change how the home base reads papers.
    SetReading(papyrus_core::homebase::Reading),
    /// Look for news from the home base now.
    SyncNow,
    /// A small picture of a PDF page (zero-based), for a `[p. N]` preview.
    PagePreview(i64, usize),
    /// What a link inside a paper's open PDF leads to.
    LinkPreview(crate::images::LinkAt, reader_rune_view::reader_core::Document, papyrus_core::linked::Link),
    /// The sections and tables of a paper's PDF.
    LoadContents(i64),
    /// (paper, page, quote, comment)
    AddHighlight(i64, usize, String, String),
    SetHighlightComment(i64, String),
    DeleteHighlight(i64),
    /// The saved comparison of these papers (their keys) with this focus.
    DeleteComparison(Vec<String>, String),
    /// (generation, papers, focus)
    Compare(u64, Vec<i64>, String),
    AddFeed(String, Vec<String>),
    DeleteFeed(i64),
    CheckFeeds(Option<i64>),
    ShowFeed(FeedQuery),
    /// Add a feed's paper to the library.
    AddFromFeed(i64, String),
    DismissFeedItem(i64),
    MarkFeedsSeen,
    /// Have Claude read papers that are waiting, unread.
    Read(Vec<i64>),
    /// Stop reading this paper (it goes back to how it was).
    Stop(i64),
    /// Take these papers out of the queue.
    Unqueue(Vec<i64>),
    /// Read this waiting paper next.
    ReadNext(i64),
    /// Hold the queue (the paper being read finishes), or go on.
    Pause(bool),
    /// Write these papers (None: all) to a `.papyrus` file; `true` includes notes, highlights,
    /// stars and reading status.
    Export(Option<Vec<i64>>, PathBuf, bool),
    /// Merge a `.papyrus` export, or add the papers of a BibTeX or RIS file. Nothing is read.
    Import(PathBuf),
}


pub enum Ev {
    Snapshot(Snapshot),
    Personal(papyrus_core::db::Personal),
    FeedPage(FeedPage),
    /// A paper's notes were saved: snapshots from here on have them.
    NotesSaved(i64, String),
    /// They could not be; an [`Ev::Error`] says why.
    NotesNotSaved(i64, String),
    Progress(i64, Status, String),
    /// Inputs added: (input, Ok((id, already there)) or the error).
    Added(Vec<(String, Result<(i64, bool), String>)>),
    SearchHits(u64, Vec<papyrus_core::db::Hit>),
    Found(u64, Result<Vec<papyrus_core::fetch::Found>, String>),
    /// The answer, and where the conversation is saved (unless that failed).
    Answer(u64, Result<(String, Option<PathBuf>), String>),
    /// The library couldn't be opened, so nothing will be loaded or saved.
    NotOpened(String),
    Error(String),
    Info(String),
    Refs(i64, Result<Vec<Reference>, String>),
    Figures(i64, Result<Vec<Shown>, String>),
    PagePreview(i64, usize, Option<rune::Pixels>),
    LinkPreview(crate::images::LinkAt, Option<crate::images::Linked>),
    Contents(i64, Result<papyrus_core::contents::Contents, String>),
    /// A paper's files came from the home base, or couldn't.
    Files(i64, Result<(), String>),
    History(i64, Vec<SummaryVersion>),
    Compared(u64, Result<(String, PathBuf), String>),
    FeedsChecked(Result<usize, String>),
    /// How the home base stands.
    Home(HomeState),
    /// A sync with the home base ended.
    Synced(SyncReport),
    /// Papers were sent to the home base, or will be when it can be reached.
    /// With every new paper that now waits to be sent.
    SentHome(usize, Vec<String>),
}

pub struct Worker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Ev>,
}

impl Worker {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

/// Notes typed over ones that never reached the library were, as far as it knows, typed over the
/// last ones that did.
fn rebase(unsaved: &HashMap<i64, (String, String)>, id: i64, text: &str, base: &mut String) {
    if let Some((lost, last)) = unsaved.get(&id)
        && (lost == base || lost == text)
    {
        base.clone_from(last);
    }
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Start the threads. `wake` is called after every event so the window polls. `sync`: keep in
/// step with the home base (not for a headless look at someone's library).
pub fn start(root: PathBuf, queue: Arc<Queue>, sync: bool, wake: impl Fn() + Send + Sync + Clone + 'static) -> Worker {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ev_tx, ev_rx) = channel::<Ev>();
    let checking_feeds = Arc::new(AtomicBool::new(false));

    // Pipeline.
    {
        let queue = queue.clone();
        let root = root.clone();
        let ev = ev_tx.clone();
        let wake = wake.clone();
        let store = cmd_tx.clone();
        std::thread::Builder::new()
            .name("papyrus-pipeline".into())
            .spawn(move || {
                papyrus_core::queue::run(&root, &queue, &mut |e| {
                    match e {
                        PipelineEvent::Progress(id, status, msg) => {
                            let _ = ev.send(Ev::Progress(id, status, msg));
                            if matches!(status, Status::Summarizing | Status::Ready) {
                                let _ = store.send(Cmd::Refresh);
                            }
                        }
                        PipelineEvent::Error(msg) => {
                            let _ = ev.send(Ev::Error(msg));
                        }
                        PipelineEvent::Finished(..) | PipelineEvent::Held(..) => {
                            let _ = store.send(Cmd::Refresh);
                        }
                    }
                    wake();
                })
            })
            .expect("pipeline thread");
    }

    // Home base.
    let (home_tx, home_rx) = channel::<()>();
    if sync {
        let ev = ev_tx.clone();
        let wake = wake.clone();
        let store = cmd_tx.clone();
        let root = root.clone();
        std::thread::Builder::new()
            .name("papyrus-home".into())
            .spawn(move || {
                papyrus_core::homebase::follow(&root, &home_rx, &mut |e| {
                    match e {
                        HomeEvent::State(s) => {
                            let _ = ev.send(Ev::Home(*s));
                        }
                        HomeEvent::Synced(r) => {
                            let _ = store.send(Cmd::Refresh);
                            let _ = ev.send(Ev::Synced(r));
                        }
                    }
                    wake();
                })
            })
            .expect("home thread");
    }

    // Watch folder (a phone has none).
    if !crate::phone::MOBILE {
        let home = home_tx.clone();
        let ev = ev_tx.clone();
        let wake = wake.clone();
        let store = cmd_tx.clone();
        let root = root.clone();
        let queue = queue.clone();
        std::thread::Builder::new()
            .name("papyrus-watch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(8));
                    let Ok(lib) = Library::open(&root) else { continue };
                    // The inbox is emptied as it is read; a watch folder of the person's own
                    // (Downloads, say) is only copied from, never changed.
                    let mut folders = vec![(lib.inbox(), true, "the inbox")];
                    let config = Config::load();
                    let folder = config.watch_folder;
                    if !folder.trim().is_empty() {
                        folders.push((papyrus_core::expand(folder.trim()), false, "the watch folder"));
                    }
                    for (dir, consume, name) in folders {
                        if !dir.is_dir() {
                            continue;
                        }
                        // With a home base, new PDFs go there to be read.
                        let taken = if config.home_base.trim().is_empty() {
                            lib.import_folder(&dir, consume).map(|(ids, errors)| {
                                let n = ids.len();
                                for id in ids {
                                    queue.push(Job::Process(id));
                                }
                                (n, errors)
                            })
                        } else {
                            lib.send_folder(&dir, consume).inspect(|(n, _)| {
                                if *n > 0 {
                                    let _ = home.send(());
                                }
                            })
                        };
                        match taken {
                            Ok((n, errors)) => {
                                if n > 0 {
                                    let _ = ev.send(Ev::Info(format!("Added {n} new PDF{} from {name}", if n == 1 { "" } else { "s" })));
                                    let _ = store.send(Cmd::Refresh);
                                    wake();
                                }
                                for e in errors {
                                    let _ = ev.send(Ev::Error(format!("{}: {e}", sentence_case(name))));
                                    wake();
                                }
                            }
                            Err(e) => {
                                let _ = ev.send(Ev::Error(format!("{}: {}", sentence_case(name), err(e))));
                                wake();
                            }
                        }
                    }
                }
            })
            .expect("watch thread");
    }

    // The index of the papers' own text, which searches use: brought in step at the start, and
    // after each change to the library. The first time takes a moment for each paper.
    let texts = sync.then(|| {
        let (tx, rx) = channel::<()>();
        let (root, ev) = (root.clone(), ev_tx.clone());
        std::thread::Builder::new()
            .name("papyrus-texts".into())
            .spawn(move || {
                let Ok(lib) = Library::open(&root) else { return };
                let mut failed = false;
                loop {
                    let r = lib.index_texts();
                    if let Err(e) = &r && !failed {
                        let _ = ev.send(Ev::Error(format!("Search can't cover the papers' full text: {e:#}")));
                    }
                    failed = r.is_err();
                    if rx.recv().is_err() {
                        return;
                    }
                    while rx.try_recv().is_ok() {}
                }
            })
            .expect("texts thread");
        tx
    });

    // Store.
    {
        let queue = queue.clone();
        let cmd_tx2 = cmd_tx.clone();
        std::thread::Builder::new()
            .name("papyrus-store".into())
            .spawn(move || {
                let lib = match Library::open(&root) {
                    Ok(l) => l,
                    Err(e) => {
                        let _ = ev_tx.send(Ev::NotOpened(err(e)));
                        wake();
                        return;
                    }
                };
                let send = |e: Ev| {
                    let _ = ev_tx.send(e);
                    wake();
                };
                let mut feed = FeedQuery::default();
                let snapshot = |lib: &Library, feed| match Snapshot::with_feed(lib, feed) {
                    Ok(s) => {
                        send(Ev::Snapshot(s));
                        if let Some(t) = &texts {
                            let _ = t.send(());
                        }
                    }
                    Err(e) => send(Ev::Error(err(e))),
                };
                let mut seen = lib.db.data_version();
                match Snapshot::with_feed(&lib, feed) {
                    Ok(s) => {
                        // Resume interrupted reads from this same snapshot, oldest first.
                        if !lib.has_home_base() && !crate::phone::MOBILE {
                            for p in s.papers.iter().rev().filter(|p| p.status.busy()) {
                                queue.push(Job::Process(p.id));
                            }
                        }
                        send(Ev::Snapshot(s));
                    }
                    Err(e) => send(Ev::Error(err(e))),
                }
                let mut lib = lib;
                // Notes that could not be saved: what they said, and the last ones that were.
                let mut unsaved: HashMap<i64, (String, String)> = HashMap::new();
                loop {
                    let cmd = match cmd_rx.recv_timeout(Duration::from_millis(1500)) {
                        Ok(c) => c,
                        Err(RecvTimeoutError::Timeout) => {
                            // Feeds are looked at every six hours while the app is open.
                            let stale = !lib.has_home_base() && !crate::phone::MOBILE && lib.feeds_due().is_ok_and(|due| !due.is_empty());
                            if stale && !checking_feeds.load(Ordering::Relaxed) {
                                spawn_feed_check(&lib.root, None, &checking_feeds, &ev_tx, &wake, false);
                            }
                            let v = lib.db.data_version();
                            if v != seen {
                                seen = v;
                                snapshot(&lib, feed);
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    // Both local edits and edits queued for a home base update this copy.
                    let personal = match &cmd {
                        Cmd::Star(id, _) | Cmd::SetReadState(id, _) | Cmd::SaveNotes(id, ..) => Some(*id),
                        _ => None,
                    };
                    let mut cmd = cmd;
                    let notes = if let Cmd::SaveNotes(id, text, base) = &mut cmd {
                        rebase(&unsaved, *id, text, base);
                        Some((*id, text.clone(), base.clone()))
                    } else {
                        None
                    };
                    let r: anyhow::Result<bool> = (|| {
                        let restored = if let Cmd::RestoreSummary(_, paper) = &cmd { Some(*paper) } else { None };
                        let cmd = if lib.has_home_base() {
                            match crate::home::ops(&lib, cmd)? {
                                Ok(ops) => {
                                    for op in ops {
                                        lib.send(op)?;
                                    }
                                    let _ = home_tx.send(());
                                    if let Some(p) = restored {
                                        send(Ev::History(p, lib.db.summary_versions(p)?));
                                    }
                                    return Ok(true);
                                }
                                Err(cmd) => cmd,
                            }
                        } else {
                            cmd
                        };
                        Ok(match cmd {
                            Cmd::Add(inputs) if lib.has_home_base() => {
                                let mut sent = 0;
                                for i in inputs {
                                    match lib.send_input(&i) {
                                        Ok(()) => {
                                            sent += 1;
                                            crate::phone::forget_handed_over(&i);
                                        }
                                        Err(e) => send(Ev::Error(err(e))),
                                    }
                                }
                                send(Ev::SentHome(sent, lib.adding().unwrap_or_default()));
                                let _ = home_tx.send(());
                                true
                            }
                            Cmd::AttachPdf(id, path) if lib.has_home_base() => {
                                lib.send_pdf(Some(&lib.db.paper(id)?.key), &path)?;
                                let _ = home_tx.send(());
                                true
                            }
                            Cmd::Add(inputs) => {
                                let mut out = Vec::new();
                                for i in inputs {
                                    let r = lib.add(&papyrus_core::fetch::resolve_link(&i));
                                    if let Ok((id, false)) = &r {
                                        queue.push(Job::Process(*id));
                                    }
                                    out.push((i, r.map_err(err)));
                                }
                                send(Ev::Added(out));
                                true
                            }
                            Cmd::Read(ids) => {
                                for id in ids {
                                    lib.db.set_status(id, Status::Queued, None)?;
                                    queue.push(Job::Process(id));
                                }
                                true
                            }
                            Cmd::Stop(id) => {
                                if !queue.stop(id) {
                                    queue.remove(&[id]);
                                    settle(&lib, id);
                                }
                                true
                            }
                            Cmd::Unqueue(ids) => {
                                for id in queue.remove(&ids) {
                                    settle(&lib, id);
                                }
                                true
                            }
                            Cmd::ReadNext(id) => {
                                queue.next(id);
                                true
                            }
                            Cmd::Pause(on) => {
                                queue.set_paused(on);
                                true
                            }
                            Cmd::Retry(id) => {
                                lib.db.set_status(id, Status::Queued, None)?;
                                queue.push(Job::Process(id));
                                true
                            }
                            Cmd::AttachPdf(id, path) => {
                                lib.attach_pdf(id, &path)?;
                                queue.push(Job::Process(id));
                                true
                            }
                            Cmd::Delete(ids) => {
                                for id in ids {
                                    if !queue.stop(id) {
                                        queue.remove(&[id]);
                                    }
                                    lib.remove(id)?;
                                }
                                true
                            }
                            Cmd::DeleteComparison(papers, focus) => {
                                lib.remove_comparison(&papers, &focus)?;
                                true
                            }
                            Cmd::Star(id, on) => {
                                lib.db.set_starred(id, on)?;
                                true
                            }
                            Cmd::AddTag(id, t) => {
                                lib.db.add_tag(id, &t, false)?;
                                lib.write_note(&lib.db.paper(id)?)?;
                                true
                            }
                            Cmd::RemoveTag(id, t) => {
                                lib.db.remove_tag(id, &t)?;
                                lib.write_note(&lib.db.paper(id)?)?;
                                true
                            }
                            Cmd::RenameTag(from, to) => {
                                lib.db.rename_tag(&from, &to)?;
                                lib.write_all_notes()?;
                                true
                            }
                            Cmd::DeleteTag(t) => {
                                lib.db.delete_tag(&t)?;
                                lib.write_all_notes()?;
                                true
                            }
                            Cmd::NewCollection(name, paper) => {
                                let c = lib.db.create_collection(&name)?;
                                if let Some(p) = paper {
                                    lib.db.set_in_collection(p, c, true)?;
                                    lib.write_note(&lib.db.paper(p)?)?;
                                }
                                true
                            }
                            Cmd::SetInCollection(p, c, on) => {
                                lib.db.set_in_collection(p, c, on)?;
                                lib.write_note(&lib.db.paper(p)?)?;
                                true
                            }
                            Cmd::DeleteCollection(c) => {
                                lib.db.delete_collection(c)?;
                                lib.write_all_notes()?;
                                true
                            }
                            Cmd::SaveNotes(id, notes, base) => {
                                if lib.edit_notes(id, Some(&base), &notes)? {
                                    send(Ev::Info("These notes were changed elsewhere at the same place: both versions are in them".into()));
                                }
                                true
                            }
                            Cmd::Search(generation, q) => {
                                send(Ev::SearchHits(generation, lib.db.search(&q)?));
                                false
                            }
                            Cmd::Find(generation, q) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let r = Library::open(&root).and_then(|l| l.find(&q)).map_err(err);
                                    let _ = ev.send(Ev::Found(generation, r));
                                    wake();
                                });
                                false
                            }
                            Cmd::DeleteAnswer(path) => {
                                lib.remove_answer(&path)?;
                                true
                            }
                            Cmd::Ask(generation, q, earlier, to) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let whole = follow_up(&q, &earlier);
                                    let r = Library::open(&root).and_then(|l| {
                                        let answer = if l.has_home_base() { l.home_base()?.ask(&whole) } else { l.ask(&whole) }?;
                                        // An answer that can't be saved is still shown.
                                        let saved = l.save_answer(to.as_deref(), Turn { question: q, answer: answer.clone() });
                                        if let Err(e) = &saved {
                                            let _ = ev.send(Ev::Error(format!("The answer was not saved: {e:#}")));
                                        }
                                        let path = saved.ok().map(|c| c.path);
                                        Ok((answer, path))
                                    });
                                    let _ = ev.send(Ev::Answer(generation, r.map_err(err)));
                                    wake();
                                });
                                false
                            }
                            Cmd::SaveConfig(c) => {
                                let was = lib.has_home_base();
                                let moved = lib.config.home_base.trim() != c.home_base.trim();
                                let wants_all = !lib.config.keeps_all_files() && c.keeps_all_files();
                                lib.config = c;
                                lib.save_config()?;
                                match (was, lib.has_home_base()) {
                                    // What waits here is the home base's to read now.
                                    (false, true) => {
                                        let view = queue.view();
                                        let ids: Vec<i64> = view.running.iter().map(|r| r.id).chain(view.waiting).collect();
                                        queue.remove(&ids);
                                        if let Some(r) = view.running {
                                            queue.stop(r.id);
                                        }
                                        let mut keys = Vec::new();
                                        for id in ids {
                                            settle(&lib, id);
                                            keys.extend(lib.db.paper(id).map(|p| p.key));
                                        }
                                        if !keys.is_empty() {
                                            lib.send(Op::Read { keys })?;
                                        }
                                    }
                                    (true, false) => {
                                        let (ids, errors) = lib.leave_home_base()?;
                                        for id in ids {
                                            // A phone reads nothing itself.
                                            if crate::phone::MOBILE {
                                                settle(&lib, id);
                                            } else {
                                                queue.push(Job::Process(id));
                                            }
                                        }
                                        for e in errors {
                                            send(Ev::Error(e));
                                        }
                                    }
                                    _ => {}
                                }
                                if wants_all && lib.has_home_base() {
                                    lib.fetch_everything()?;
                                }
                                if moved || wants_all {
                                    let _ = home_tx.send(());
                                }
                                true
                            }
                            Cmd::Refresh => true,
                            Cmd::SetReadState(id, st) => {
                                lib.db.set_read_state(id, st)?;
                                lib.write_note(&lib.db.paper(id)?)?;
                                true
                            }
                            Cmd::Reread(id, model, effort) => {
                                lib.db.set_status(id, Status::Queued, Some("Waiting to be read again"))?;
                                queue.push(Job::Reread(id, model, effort));
                                true
                            }
                            Cmd::RestoreSummary(version, paper) => {
                                lib.restore_summary(version, paper)?;
                                send(Ev::History(paper, lib.db.summary_versions(paper)?));
                                true
                            }
                            Cmd::LoadHistory(id) => {
                                send(Ev::History(id, lib.db.summary_versions(id)?));
                                false
                            }
                            Cmd::LoadFigures(id, again) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let r = load_figures(&root, id, again).map_err(err);
                                    let _ = ev.send(Ev::Figures(id, r));
                                    wake();
                                });
                                false
                            }
                            Cmd::OpenFiles(id) => {
                                if lib.files_away(id)? {
                                    let root = lib.root.clone();
                                    let ev = ev_tx.clone();
                                    let wake = wake.clone();
                                    std::thread::spawn(move || {
                                        let r = Library::open(root).and_then(|l| {
                                            l.fetch_paper(id)?;
                                            let p = l.db.paper(id)?;
                                            anyhow::ensure!(p.pdf.is_none() || l.pdf_path(&p).is_some(), "it has no PDF for this paper");
                                            Ok(())
                                        });
                                        let r = r.map_err(err);
                                        let _ = ev.send(Ev::Files(id, r));
                                        wake();
                                    });
                                } else if lib.pdf_path(&lib.db.paper(id)?).is_none() {
                                    send(Ev::Files(id, Err("it has no PDF for this paper".into())));
                                } else {
                                    lib.opened(id)?;
                                }
                                false
                            }
                            Cmd::SyncNow => {
                                let _ = home_tx.send(());
                                false
                            }
                            Cmd::PagePreview(id, page) => {
                                // Always complete the request, even if the paper was removed.
                                let pdf = lib.db.paper(id).ok().and_then(|p| lib.pdf_path(&p));
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    // Twice the card's width, for a sharp picture on a Retina screen.
                                    let px = pdf.and_then(|p| papyrus_core::figures::page_rgba(&p, page, 760).ok()).map(|(w, h, rgba)| rune::Pixels::from_rgba(w, h, rgba));
                                    let _ = ev.send(Ev::PagePreview(id, page, px));
                                    wake();
                                });
                                false
                            }
                            Cmd::LinkPreview(at, doc, link) => {
                                let figures = lib.db.paper(at.0).ok().map(|p| lib.figures_dir(&p.key));
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let _ = ev.send(Ev::LinkPreview(at, linked(&doc, &link, figures.as_deref())));
                                    wake();
                                });
                                false
                            }
                            Cmd::LoadContents(id) => {
                                let pdf = lib.db.paper(id).ok().and_then(|p| lib.pdf_path(&p));
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let r = pdf.ok_or_else(|| "it isn't here".to_string()).and_then(|p| papyrus_core::contents::read(&p).map_err(err));
                                    let _ = ev.send(Ev::Contents(id, r));
                                    wake();
                                });
                                false
                            }
                            Cmd::LoadRefs(id, again) => {
                                if !again && lib.db.refs_fetched(id)? {
                                    send(Ev::Refs(id, Ok(lib.db.refs_of(id)?)));
                                    false
                                } else {
                                    let root = lib.root.clone();
                                    let ev = ev_tx.clone();
                                    let wake = wake.clone();
                                    let store = cmd_tx2.clone();
                                    std::thread::spawn(move || {
                                        let r = Library::open(&root).and_then(|l| l.fetch_refs(id)).map_err(err);
                                        let _ = ev.send(Ev::Refs(id, r));
                                        let _ = store.send(Cmd::Refresh);
                                        wake();
                                    });
                                    false
                                }
                            }
                            Cmd::AddHighlight(id, page, quote, comment) => {
                                lib.db.add_highlight(id, page, &quote, &comment)?;
                                lib.write_note(&lib.db.paper(id)?)?;
                                true
                            }
                            Cmd::SetHighlightComment(h, comment) => {
                                let p = lib.db.set_highlight_comment(h, &comment)?;
                                lib.write_note(&lib.db.paper(p)?)?;
                                true
                            }
                            Cmd::DeleteHighlight(h) => {
                                if let Some(p) = lib.db.delete_highlight(h)? {
                                    lib.write_note(&lib.db.paper(p)?)?;
                                }
                                true
                            }
                            Cmd::Compare(generation, ids, focus) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let r = Library::open(&root).and_then(|l| compare(&l, &ids, &focus)).map_err(err);
                                    let _ = ev.send(Ev::Compared(generation, r));
                                    wake();
                                });
                                false
                            }
                            Cmd::SetReading(r) => {
                                let home = lib.home_base()?;
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                let news = home_tx.clone();
                                std::thread::spawn(move || {
                                    let _ = ev.send(match home.set_reading(&r) {
                                        Ok(()) => Ev::Info("Saved on the home base, from the next paper on".into()),
                                        Err(e) => Ev::Error(format!("Not changed. {}", err(e))),
                                    });
                                    // What it says now shows again, changed or not.
                                    let _ = news.send(());
                                    wake();
                                });
                                false
                            }
                            Cmd::Export(ids, path, personal) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let r = Library::open(&root).and_then(|l| l.export_archive(ids.as_deref(), &path, personal));
                                    let _ = ev.send(match r {
                                        Ok(r) => Ev::Info(format!(
                                            "Exported {} paper{} to {}",
                                            r.papers,
                                            if r.papers == 1 { "" } else { "s" },
                                            r.path.file_name().map_or_else(|| r.path.display().to_string(), |n| n.to_string_lossy().into_owned())
                                        )),
                                        Err(e) => Ev::Error(format!("Export failed: {}", err(e))),
                                    });
                                    wake();
                                });
                                false
                            }
                            Cmd::Import(path) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                let store = cmd_tx2.clone();
                                let home = home_tx.clone();
                                std::thread::spawn(move || {
                                    let r = Library::open(&root).and_then(|l| {
                                        let r = l.import_file(&path)?;
                                        if l.has_home_base() {
                                            l.send_papers(&[&r.added[..], &r.merged[..]].concat())?;
                                            let _ = home.send(());
                                        }
                                        Ok(r)
                                    });
                                    match r {
                                        Ok(r) => {
                                            // Nothing is read here: unread papers wait for the person.
                                            for e in &r.errors {
                                                let _ = ev.send(Ev::Error(format!("Import: {e}")));
                                            }
                                            let _ = ev.send(Ev::Info(r.line()));
                                            let _ = store.send(Cmd::Refresh);
                                        }
                                        Err(e) => {
                                            let _ = ev.send(Ev::Error(format!("Import failed: {}", err(e))));
                                        }
                                    }
                                    wake();
                                });
                                false
                            }
                            Cmd::AddFeed(query, sources) => {
                                let id = lib.db.add_feed(&query, &sources)?;
                                spawn_feed_check(&lib.root, Some(id), &checking_feeds, &ev_tx, &wake, true);
                                true
                            }
                            Cmd::DeleteFeed(id) => {
                                lib.db.delete_feed(id)?;
                                true
                            }
                            Cmd::ShowFeed(query) => {
                                // Switching topics doesn't need another whole library snapshot.
                                let page = query.load(&lib)?;
                                feed = query;
                                send(Ev::FeedPage(page));
                                false
                            }
                            Cmd::CheckFeeds(only) => {
                                spawn_feed_check(&lib.root, only, &checking_feeds, &ev_tx, &wake, true);
                                false
                            }
                            Cmd::AddFromFeed(item, ident) => {
                                let r = lib.add(&ident);
                                if let Ok((id, false)) = &r {
                                    queue.push(Job::Process(*id));
                                }
                                if r.is_ok() {
                                    lib.db.dismiss_feed_item(item)?;
                                }
                                send(Ev::Added(vec![(ident, r.map_err(err))]));
                                true
                            }
                            Cmd::DismissFeedItem(item) => {
                                lib.db.dismiss_feed_item(item)?;
                                true
                            }
                            Cmd::MarkFeedsSeen => {
                                lib.db.mark_feed_items_seen()?;
                                true
                            }
                        })
                    })();
                    match r {
                        Ok(true) => {
                            if let Some((id, text, _)) = notes {
                                unsaved.remove(&id);
                                send(Ev::NotesSaved(id, text));
                            }
                            let version = lib.db.data_version();
                            // Another connection (sync, pipeline, CLI) may have changed more.
                            // Never advance its version on a partial update.
                            if let Some(id) = personal && version == seen && let Ok(edit) = lib.db.personal(id) {
                                send(Ev::Personal(edit));
                            } else {
                                seen = version;
                                snapshot(&lib, feed);
                            }
                        }
                        Ok(false) => {}
                        Err(e) => {
                            if let Some((id, text, base)) = notes {
                                unsaved.insert(id, (text.clone(), base));
                                send(Ev::NotesNotSaved(id, text));
                            }
                            send(Ev::Error(err(e)));
                        }
                    }
                }
            })
            .expect("store thread");
    }

    Worker { tx: cmd_tx, rx: ev_rx }
}

/// Compare papers, here or on the home base; the comparison is saved here either way.
fn compare(lib: &Library, ids: &[i64], focus: &str) -> anyhow::Result<(String, PathBuf)> {
    if !lib.has_home_base() {
        return lib.compare(ids, focus);
    }
    let papers: Vec<Paper> = ids.iter().map(|id| lib.db.paper(*id)).collect::<anyhow::Result<_>>()?;
    let keys: Vec<String> = papers.iter().map(|p| p.key.clone()).collect();
    let md = lib.home_base()?.compare(&keys, focus)?;
    let path = lib.save_comparison(&papers, focus, &md)?;
    Ok((md, path))
}

/// Check feeds on a thread of its own (network), unless a check is already running.
fn spawn_feed_check(root: &std::path::Path, only: Option<i64>, busy: &Arc<AtomicBool>, ev: &Sender<Ev>, wake: &(impl Fn() + Send + Sync + Clone + 'static), report: bool) {
    if busy.swap(true, Ordering::SeqCst) {
        return;
    }
    let root = root.to_path_buf();
    let busy = busy.clone();
    let ev = ev.clone();
    let wake = wake.clone();
    std::thread::spawn(move || {
        let r = Library::open(&root).and_then(|l| if report { l.check_feeds(only) } else { l.check_due_feeds() }).map_err(err);
        busy.store(false, Ordering::SeqCst);
        if report || r.as_ref().is_ok_and(|n| *n > 0) {
            let _ = ev.send(Ev::FeedsChecked(r));
        }
        wake();
    });
}

/// "the inbox" → "The inbox".
fn sentence_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}


/// A figure ready to show: its image decoded.
pub struct Shown {
    pub figure: papyrus_core::figures::Figure,
    pub path: PathBuf,
    pub pixels: rune::Pixels,
}

/// Load a paper's figures (finding them in its PDF if need be) and decode their images.
pub fn load_figures(root: &std::path::Path, id: i64, again: bool) -> anyhow::Result<Vec<Shown>> {
    let lib = Library::open(root)?;
    let p = lib.db.paper(id)?;
    // They may be on the home base, with the PDF they would be found in.
    if lib.files_away(id)? {
        lib.fetch_paper(id)?;
    }
    let dir = lib.figures_dir(&p.key);
    let fresh = again || papyrus_core::figures::load(&dir).is_none();
    if again {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let figures = lib.figures(&p)?;
    if fresh {
        // The note shows them too.
        lib.write_note(&p)?;
    }
    Ok(figures
        .into_iter()
        .filter_map(|figure| {
            let path = dir.join(&figure.file);
            let (w, h, rgba) = decode_png(&std::fs::read(&path).ok()?)?;
            Some(Shown { figure, path, pixels: rune::Pixels::from_rgba(w, h, rgba) })
        })
        .collect())
}

/// What a link leads to: the figure it names, if that was found, or the place in the PDF.
fn linked(doc: &reader_rune_view::reader_core::Document, link: &papyrus_core::linked::Link, figures: Option<&std::path::Path>) -> Option<crate::images::Linked> {
    use papyrus_core::linked;
    // Twice the card's width, for a sharp picture on a Retina screen.
    let wide = 2 * crate::ui::preview::WIDTH as u32;
    let found = figures.and_then(|dir| Some((dir, papyrus_core::figures::load(dir)?)));
    let figure = found.as_ref().and_then(|(dir, all)| {
        let f = linked::figure(doc, link, all)?;
        let (w, h, rgba) = decode_png(&std::fs::read(dir.join(&f.file)).ok()?)?;
        let (w, h, rgba) = shrink(w, h, rgba, wide);
        Some(crate::images::Linked { pixels: rune::Pixels::from_rgba(w, h, rgba), figure: Some(f.label.clone()), points: w as f32 })
    });
    figure.or_else(|| {
        let e = linked::excerpt(doc, link, wide)?;
        Some(crate::images::Linked { pixels: rune::Pixels::from_rgba(e.width, e.height, e.rgba), figure: None, points: e.points })
    })
}

/// An opaque picture brought down to `to` pixels wide, each the mean of those it stands for: drawn
/// small from its full size, a figure's lines and letters break up.
fn shrink(w: u32, h: u32, rgba: Vec<u8>, to: u32) -> (u32, u32, Vec<u8>) {
    if w <= to || to == 0 {
        return (w, h, rgba);
    }
    let (nw, nh) = (to, ((u64::from(h) * u64::from(to)).div_ceil(u64::from(w)) as u32).max(1));
    let span = |i: u32, n: u32, of: u32| {
        let at = |i: u32| (u64::from(i) * u64::from(of) / u64::from(n)) as usize;
        at(i)..at(i + 1).max(at(i) + 1)
    };
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let (mut sum, mut n) = ([0u32; 4], 0);
            for sy in span(y, nh, h) {
                for sx in span(x, nw, w) {
                    let i = (sy * w as usize + sx) * 4;
                    sum.iter_mut().zip(&rgba[i..i + 4]).for_each(|(s, v)| *s += u32::from(*v));
                    n += 1;
                }
            }
            out.extend(sum.map(|s| (s / n) as u8));
        }
    }
    (nw, nh, out)
}

/// A PNG as RGBA8.
fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|&[g, a]| [g, g, g, a]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((info.width, info.height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_shrinks_to_the_mean_of_its_pixels() {
        let row = |v: [u8; 4]| v.iter().flat_map(|&g| [g, g, g, 255]).collect::<Vec<u8>>();
        let px = [row([0, 100, 200, 200]), row([100, 200, 0, 0])].concat();
        assert_eq!(shrink(4, 2, px.clone(), 2), (2, 1, vec![100, 100, 100, 255, 100, 100, 100, 255]));
        assert_eq!(shrink(4, 2, px.clone(), 9).2, px, "never made larger");
        assert_eq!(shrink(5, 1, vec![7; 20], 3).2, [7; 12]);
    }

    #[test]
    fn notes_typed_over_ones_that_were_not_saved_start_from_the_last_that_were() {
        let unsaved = HashMap::from([(1, ("lost".to_string(), "saved".to_string()))]);
        for (id, text, base, want) in [(1, "lost, and more", "lost", "saved"), (1, "lost", "anything", "saved"), (1, "new", "from the phone", "from the phone"), (2, "lost", "x", "x")] {
            let mut base = base.to_string();
            rebase(&unsaved, id, text, &mut base);
            assert_eq!(base, want, "{id} {text}");
        }
    }
}
