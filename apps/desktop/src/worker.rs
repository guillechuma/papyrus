//! Everything slow or touching disk runs off the UI thread.
//!
//! - The **store** thread owns a `Library` and applies quick edits (tags, stars, collections),
//!   runs searches, and sends a fresh [`Snapshot`] after each change or when another process
//!   (the CLI) changed the database.
//! - The **pipeline** thread processes papers one at a time (fetch → read → summarize).
//! - Each question to the library runs on its own thread.
//!
//! Every answer arrives as an [`Ev`] and wakes the window.

use papyrus_core::{Collection, Config, Library, LinkView, Paper, Status, TagCount};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Snapshot {
    pub papers: Vec<Paper>,
    pub tags: Vec<TagCount>,
    pub collections: Vec<Collection>,
    pub links: HashMap<i64, Vec<LinkView>>,
    pub config: Config,
}

impl Snapshot {
    pub fn load(lib: &Library) -> anyhow::Result<Snapshot> {
        let papers = lib.db.papers()?;
        let mut links = HashMap::new();
        for p in &papers {
            let l = lib.db.links_of(p.id)?;
            if !l.is_empty() {
                links.insert(p.id, l);
            }
        }
        Ok(Snapshot { papers, tags: lib.db.tag_counts()?, collections: lib.db.collections()?, links, config: lib.config.clone() })
    }
}

pub enum Cmd {
    Add(Vec<String>),
    Retry(i64),
    AttachPdf(i64, PathBuf),
    Delete(i64),
    Star(i64, bool),
    AddTag(i64, String),
    RemoveTag(i64, String),
    RenameTag(String, String),
    DeleteTag(String),
    /// Create a collection, optionally putting a paper in it.
    NewCollection(String, Option<i64>),
    SetInCollection(i64, i64, bool),
    DeleteCollection(i64),
    SaveNotes(i64, String),
    Search(u64, String),
    Ask(u64, String),
    SaveConfig(Config),
    Refresh,
}

pub enum Ev {
    Snapshot(Snapshot),
    Progress(i64, Status, String),
    /// Inputs added: (input, Ok((id, already there)) or the error).
    Added(Vec<(String, Result<(i64, bool), String>)>),
    SearchHits(u64, Vec<i64>),
    Answer(u64, Result<String, String>),
    Error(String),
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

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Start the threads. `wake` is called after every event so the window polls.
pub fn start(root: PathBuf, wake: impl Fn() + Send + Sync + Clone + 'static) -> Worker {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ev_tx, ev_rx) = channel::<Ev>();
    let (job_tx, job_rx) = channel::<i64>();

    // Pipeline.
    {
        let root = root.clone();
        let ev = ev_tx.clone();
        let wake = wake.clone();
        let store = cmd_tx.clone();
        std::thread::Builder::new()
            .name("papyrus-pipeline".into())
            .spawn(move || {
                while let Ok(id) = job_rx.recv() {
                    // Opened per paper, so changed settings apply to the next one.
                    let lib = match Library::open(&root) {
                        Ok(l) => l,
                        Err(e) => {
                            let _ = ev.send(Ev::Error(err(e)));
                            wake();
                            continue;
                        }
                    };
                    // A malformed PDF must not take the queue down with it.
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        lib.process(id, &mut |status, msg| {
                            let _ = ev.send(Ev::Progress(id, status, msg.to_string()));
                            wake();
                            if matches!(status, Status::Summarizing | Status::Ready) {
                                let _ = store.send(Cmd::Refresh);
                            }
                        })
                    }));
                    if r.is_err() {
                        let msg = "Papyrus crashed while reading this paper (the PDF may be malformed). Try another copy of the PDF.";
                        let _ = lib.db.set_status(id, Status::Failed, Some(msg));
                        let _ = ev.send(Ev::Progress(id, Status::Failed, msg.into()));
                    }
                    let _ = store.send(Cmd::Refresh);
                    wake();
                }
            })
            .expect("pipeline thread");
    }

    // Store.
    {
        let cmd_tx2 = cmd_tx.clone();
        std::thread::Builder::new()
            .name("papyrus-store".into())
            .spawn(move || {
                let lib = match Library::open(&root) {
                    Ok(l) => l,
                    Err(e) => {
                        let _ = ev_tx.send(Ev::Error(err(e)));
                        wake();
                        return;
                    }
                };
                let send = |e: Ev| {
                    let _ = ev_tx.send(e);
                    wake();
                };
                let snapshot = |lib: &Library| match Snapshot::load(lib) {
                    Ok(s) => send(Ev::Snapshot(s)),
                    Err(e) => send(Ev::Error(err(e))),
                };
                // Papers left mid-way by an earlier run start again.
                if let Ok(papers) = lib.db.papers() {
                    for p in papers.iter().rev().filter(|p| p.status.busy()) {
                        let _ = job_tx.send(p.id);
                    }
                }
                snapshot(&lib);
                let mut seen = lib.db.data_version();
                let mut lib = lib;
                let _ = cmd_tx2;
                loop {
                    let cmd = match cmd_rx.recv_timeout(Duration::from_millis(1500)) {
                        Ok(c) => c,
                        Err(RecvTimeoutError::Timeout) => {
                            let v = lib.db.data_version();
                            if v != seen {
                                seen = v;
                                snapshot(&lib);
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    let r: anyhow::Result<bool> = (|| {
                        Ok(match cmd {
                            Cmd::Add(inputs) => {
                                let mut out = Vec::new();
                                for i in inputs {
                                    let r = lib.add(&i);
                                    if let Ok((id, false)) = &r {
                                        let _ = job_tx.send(*id);
                                    }
                                    out.push((i, r.map_err(err)));
                                }
                                send(Ev::Added(out));
                                true
                            }
                            Cmd::Retry(id) => {
                                lib.db.set_status(id, Status::Queued, None)?;
                                let _ = job_tx.send(id);
                                true
                            }
                            Cmd::AttachPdf(id, path) => {
                                lib.attach_pdf(id, &path)?;
                                let _ = job_tx.send(id);
                                true
                            }
                            Cmd::Delete(id) => {
                                lib.remove(id)?;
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
                            Cmd::SaveNotes(id, notes) => {
                                lib.db.set_user_notes(id, &notes)?;
                                lib.write_note(&lib.db.paper(id)?)?;
                                true
                            }
                            Cmd::Search(generation, q) => {
                                send(Ev::SearchHits(generation, lib.db.search(&q, 500)?));
                                false
                            }
                            Cmd::Ask(generation, q) => {
                                let root = lib.root.clone();
                                let ev = ev_tx.clone();
                                let wake = wake.clone();
                                std::thread::spawn(move || {
                                    let r = Library::open(&root).and_then(|l| l.ask(&q)).map_err(err);
                                    let _ = ev.send(Ev::Answer(generation, r));
                                    wake();
                                });
                                false
                            }
                            Cmd::SaveConfig(c) => {
                                lib.config = c;
                                lib.save_config()?;
                                true
                            }
                            Cmd::Refresh => true,
                        })
                    })();
                    match r {
                        Ok(true) => {
                            seen = lib.db.data_version();
                            snapshot(&lib);
                        }
                        Ok(false) => {}
                        Err(e) => send(Ev::Error(err(e))),
                    }
                }
            })
            .expect("store thread");
    }

    Worker { tx: cmd_tx, rx: ev_rx }
}
