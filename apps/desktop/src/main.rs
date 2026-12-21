//! Papyrus: a scientific paper reader, summarizer and knowledge base.
//!
//! `cargo run -p papyrus` opens the window on `~/Papyrus` (or `$PAPYRUS_HOME`).
//! Headless: `-- --snap out.png [--scene NAME]`, `-- --tree tree.json`, `-- --list-scenes`.

mod queue;
mod state;
mod theme;
mod ui;
mod worker;

use papyrus_core::{Library, default_root};
use rune::{AppSpec, KeyEvent, Tx, Waker};
use state::{App, Filter, Page, Tab};
use worker::Snapshot;

fn init() -> App {
    let root = default_root();
    // The first frame shows the library as it is; workers keep it current from then on.
    let snap = Library::open(&root).and_then(|l| Snapshot::load(&l)).unwrap_or_default();
    App::new(root, snap)
}

fn setup(s: &mut App, waker: Waker) {
    s.pdf.set_fit(reader_rune_view::Fit::Width);
    s.pdf.setup(waker.clone());
    s.math.set_waker(waker.clone());
    let w = waker.clone();
    s.worker = Some(worker::start(s.root.clone(), s.reading_queue.clone(), move || w()));
    s.load_notes();
}

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let changed = s.tick(now, tx);
    s.pdf.poll(tx) | s.math.changed() | changed
}

fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if rune_kit::shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    if ev.is_command('n') || ev.is_command('l') {
        s.page = Page::Library;
        tx.focus("add-input", true);
        return true;
    }
    if ev.is_command('f') {
        s.page = Page::Library;
        tx.focus("search-input", true);
        return true;
    }
    if ev.is_command('k') {
        s.page = Page::Ask;
        tx.focus("ask-input", true);
        return true;
    }
    if ev.is_command(',') {
        s.page = Page::Settings;
        return true;
    }
    if s.page == Page::Library && !tx.text_focused() {
        // Up/down walk the list; 1-6 pick a tab.
        let ids: Vec<i64> = s.visible().iter().map(|p| p.id).collect();
        let at = s.selected.and_then(|id| ids.iter().position(|x| *x == id));
        let step = |d: isize| at.map_or(0, |i| (i as isize + d).clamp(0, ids.len() as isize - 1) as usize);
        let text = if let rune::Key::Text(t) = &ev.key { t.as_str() } else { "" };
        let no_mods = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl;
        match (&ev.key, text) {
            (rune::Key::Down, _) | (_, "j") if !ids.is_empty() && no_mods => {
                s.save_notes();
                s.select(ids[step(1)]);
                return true;
            }
            (rune::Key::Up, _) | (_, "k") if !ids.is_empty() && no_mods => {
                s.save_notes();
                s.select(ids[step(-1)]);
                return true;
            }
            (_, "h") if no_mods && s.tab == Tab::Pdf => {
                if s.capture_highlight() {
                    tx.focus("highlight-note", false);
                }
                return true;
            }
            (_, "f") if no_mods && s.selected.is_some() => {
                let on = !s.reading;
                s.set_reading(on, tx);
                return true;
            }
            (_, "/") if no_mods => {
                tx.focus("search-input", true);
                return true;
            }
            (_, "s") if no_mods && s.tab != Tab::Pdf => {
                if let Some(p) = s.selected_paper() {
                    let (id, on) = (p.id, !p.starred);
                    s.send(worker::Cmd::Star(id, on));
                }
                return true;
            }
            (_, d @ ("1" | "2" | "3" | "4" | "5" | "6" | "7")) if no_mods => {
                s.tab = Tab::ALL[d.parse::<usize>().unwrap_or(1) - 1];
                return true;
            }
            _ => {}
        }
    }
    if ev.key == rune::Key::Escape && s.compare_mode {
        s.compare_mode = false;
        return true;
    }
    if ev.key == rune::Key::Escape && s.highlight_draft.is_some() {
        s.highlight_draft = None;
        return true;
    }
    if ev.key == rune::Key::Escape && s.reading {
        s.set_reading(false, tx);
        return true;
    }
    if ev.key == rune::Key::Escape && !s.search.text.is_empty() {
        ui::list::clear_search(s);
        return true;
    }
    false
}

/// Select the summarized paper with the most links (for scenes).
fn ready(s: &mut App) {
    let best = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Ready).max_by_key(|p| s.snap.links.get(&p.id).map_or(0, Vec::len)).map(|p| p.id);
    if let Some(id) = best {
        s.select(id);
    }
}

/// Named states for headless snapshots (`--scene NAME`).
#[allow(clippy::type_complexity)]
static SCENES: &[(&str, fn(&mut App))] = &[
    ("overview", |s| { ready(s); s.tab = Tab::Overview; }),
    ("methods", |s| { ready(s); s.tab = Tab::Methods; }),
    ("results", |s| { ready(s); s.tab = Tab::Results; }),
    ("connections", |s| { ready(s); s.tab = Tab::Connections; }),
    ("notes", |s| { ready(s); s.tab = Tab::Notes; }),
    ("pdf", |s| { ready(s); s.tab = Tab::Pdf; }),
    ("reading", |s| { ready(s); s.tab = Tab::Results; s.reading = true; }),
    ("unread", |s| {
        s.set_filter(Filter::Unread);
        if let Some(id) = s.visible().first().map(|p| p.id) {
            s.select(id);
        }
    }),
    ("figures", |s| {
        ready(s);
        s.tab = Tab::Figures;
        if let Some(id) = s.selected {
            let r = worker::load_figures(&s.root, id, false).map_err(|e| e.to_string());
            s.figures.insert(id, r);
        }
    }),
    ("needs-pdf", |s| {
        if let Some(id) = s.snap.papers.iter().find(|p| p.status == papyrus_core::Status::NeedsPdf).map(|p| p.id) {
            s.select(id);
        }
    }),
    ("feed-subject", |s| {
        s.page = Page::Feed;
        s.feed_subject = Some(3);
    }),
    ("feed-subjects", |s| {
        s.page = Page::Feed;
        s.subject_open = true;
    }),
    ("queue", |s| {
        // A made-up queue, held paused so nothing is read.
        use queue::{Done, Outcome, Running};
        s.reading_queue.set_paused(true);
        let ids: Vec<i64> = s.snap.papers.iter().map(|p| p.id).collect();
        let mut q = s.reading_queue.state();
        if let Some((first, rest)) = ids.split_first() {
            let started = std::time::Instant::now() - std::time::Duration::from_secs(134);
            q.running = Some(Running { id: *first, started, model: "opus".into(), effort: "medium".into() });
            q.waiting.extend(rest.iter().map(|id| queue::Job::Process(*id)));
            q.done.push_back(Done { id: *first, took: std::time::Duration::from_secs(192), model: "opus".into(), effort: "medium".into(), outcome: Outcome::Read });
            q.done.push_back(Done { id: *first, took: std::time::Duration::from_secs(41), model: "sonnet".into(), effort: "low".into(), outcome: Outcome::Stopped });
        }
        drop(q);
        s.page = Page::Queue;
    }),
    ("queue-paper", |s| {
        // A paper waiting second in line, seen in the library.
        (SCENES.iter().find(|(n, _)| *n == "queue").unwrap().1)(s);
        let Some(id) = s.reading_queue.view().waiting.get(1).copied() else { return };
        s.set_filter(Filter::All);
        s.select(id);
    }),
    ("reading-pdf", |s| { ready(s); s.tab = Tab::Pdf; s.reading = true; }),
    ("ask", |s| s.page = Page::Ask),
    ("tags", |s| s.page = Page::Tags),
    ("settings", |s| s.page = Page::Settings),
    ("needs-pdf", |s| {
        s.set_filter(Filter::NeedsPdf);
    }),
    ("second", |s| {
        if let Some(id) = s.snap.papers.get(1).map(|p| p.id) {
            s.select(id);
        }
    }),
    ("search", |s| {
        s.search = rune::TextEdit::new("dispersion");
        let ids = Library::open(&s.root).and_then(|l| l.db.search("dispersion", 50)).unwrap_or_default();
        s.hits = Some(ids);
    }),
    ("drop", |s| s.drop_hover = true),
    ("feed", |s| s.page = Page::Feed),
    ("to-read", |s| s.set_filter(Filter::Reading(papyrus_core::ReadState::ToRead))),
    ("reread", |s| {
        ready(s);
        s.open_reread();
        // Scenes have no worker: load the history directly.
        if let Some(id) = s.selected {
            let v = Library::open(&s.root).and_then(|l| l.db.summary_versions(id)).unwrap_or_default();
            s.history.insert(id, v);
        }
    }),
    ("refs", |s| {
        ready(s);
        s.tab = Tab::Connections;
        if let Some(id) = s.selected {
            let r = Library::open(&s.root).and_then(|l| l.db.refs_of(id)).map_err(|e| e.to_string());
            s.refs.insert(id, r);
        }
    }),
    ("picking", |s| {
        s.compare_mode = true;
        let ids: Vec<i64> = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Ready).take(3).map(|p| p.id).collect();
        s.compare_sel = ids;
    }),
    ("compare", |s| {
        let ids: Vec<i64> = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Ready && p.key != "li2013aligning").map(|p| p.id).collect();
        let dir = s.root.join("comparisons");
        let file = std::fs::read_dir(&dir).ok().and_then(|mut d| d.next()).and_then(|e| e.ok()).map(|e| e.path());
        let result = file.map(|f| {
            let md = std::fs::read_to_string(&f).unwrap_or_default();
            let body = md.splitn(3, "---").nth(2).unwrap_or("").lines().skip_while(|l| !l.starts_with("## ")).collect::<Vec<_>>().join("\n");
            Ok((body, f))
        });
        s.compare = Some(state::CompareRun { generation: 1, ids, focus: "small sample sizes".into(), result });
        s.page = Page::Compare;
    }),
];

fn main() {
    let spec = AppSpec {
        fonts: theme::FONTS,
        families: (theme::FAMILY, theme::FAMILY),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: SCENES,
        min_size: Some((900.0, 560.0)),
        ..AppSpec::new("Papyrus", (1360.0, 860.0), init, ui::view)
    };
    rune::App::new(spec).compositor(reader_rune_view::PdfCompositor::new(|s: &App| &s.pdf)).run();
    reader_rune_view::gpu::settle();
}
