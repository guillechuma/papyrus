//! Papyrus: a scientific paper reader, summarizer and knowledge base.
//!
//! `cargo run -p papyrus` opens the window on `~/Papyrus` (or `$PAPYRUS_HOME`).
//! Headless: `-- --snap out.png [--scene NAME]`, `-- --tree tree.json`, `-- --list-scenes`.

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
    s.worker = Some(worker::start(s.root.clone(), move || w()));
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
            (_, d @ ("1" | "2" | "3" | "4" | "5" | "6")) if no_mods => {
                s.tab = Tab::ALL[d.parse::<usize>().unwrap_or(1) - 1];
                return true;
            }
            _ => {}
        }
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
    ("methods", |s| { ready(s); s.tab = Tab::Methods; }),
    ("results", |s| { ready(s); s.tab = Tab::Results; }),
    ("connections", |s| { ready(s); s.tab = Tab::Connections; }),
    ("notes", |s| { ready(s); s.tab = Tab::Notes; }),
    ("pdf", |s| { ready(s); s.tab = Tab::Pdf; }),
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
