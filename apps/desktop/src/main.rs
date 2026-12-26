//! Papyrus: a scientific paper reader, summarizer and knowledge base.
//!
//! `cargo run -p papyrus` opens the window on `~/Papyrus` (or `$PAPYRUS_HOME`).
//! Headless: `-- --snap out.png [--scene NAME]`, `-- --tree tree.json`, `-- --list-scenes`.

mod images;
mod keys;
pub(crate) use papyrus_core::queue;
mod snapshot;
mod state;
mod theme;
mod alerts;
mod home;
mod phone;
mod place;
mod touch;
mod undo;
mod ui;
mod worker;

use papyrus_core::{Library, default_root};
use rune::{AppSpec, Tx, Waker};
use state::{App, Filter, Page, Tab};
use worker::Snapshot;

fn init() -> App {
    let root = default_root();
    // The first frame shows the library as it is; workers keep it current from then on.
    let snap = Library::open(&root).and_then(|l| Snapshot::load(&l)).unwrap_or_default();
    let mut app = App::new(root, snap);
    // Headless runs (snapshots, scripts, layout dumps) on your library start fresh and leave
    // no trace; on another one (PAPYRUS_HOME, as tests use) they behave as the app does.
    if !headless() || std::env::var_os("PAPYRUS_HOME").is_some() {
        app.restore_place();
    }
    app
}

/// A snapshot, script or layout dump, with no window.
fn headless() -> bool {
    std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--tree" | "--script" | "--list-scenes"))
}

fn setup(s: &mut App, waker: Waker) {
    if !headless() {
        alerts::setup(s, waker.clone());
    }
    s.wake = Some(waker.clone());
    s.pdf.set_fit(reader_rune_view::Fit::Width);
    s.pdf.setup(waker.clone());
    s.math.set_waker(waker.clone());
    let w = waker.clone();
    // The workers would put the real state back over a staged one.
    if !s.staged {
        s.worker = Some(worker::start(s.root.clone(), s.reading_queue.clone(), !headless() || std::env::var_os("PAPYRUS_HOME").is_some(), move || w()));
    }
    s.load_notes();
    s.set_screens();
}

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let changed = s.tick(now, tx) | s.take_alert_clicks();
    s.keep_place(tx);
    s.keep_tab_scroll(tx);
    let changed = changed | s.keep_screens(tx);
    let changed = changed | s.keep_page_theme();
    let changed = changed | s.pdf_touch.poll(&mut s.pdf, now, tx);
    let changed = changed | s.pdf.poll(tx) | s.pdf_tiles_changed();
    s.keep_contents();
    s.math.changed() | s.zoom.poll(now, tx) | changed
}

/// Select the summarized paper with the most links (for scenes).
fn ready(s: &mut App) {
    let best = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Ready).max_by_key(|p| s.snap.links.get(&p.id).map_or(0, Vec::len)).map(|p| p.id);
    if let Some(id) = best {
        s.open_paper(id);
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
    // Scenes start before the PDF is laid out: with `--at 4`.
    ("pdf-find", |s| {
        ready(s);
        s.show_page(0);
        s.pdf_find = Some(rune::TextEdit::new("microbiome"));
        s.pdf_find_changed();
    }),
    ("pdf-contents", |s| {
        ready(s);
        s.show_page(0);
        s.contents_open = true;
    }),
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
    ("attention", |s| s.set_filter(Filter::Attention)),
    ("tagged", |s| {
        if let Some(t) = s.snap.tags.first().map(|t| t.tag.clone()) {
            s.set_filter(Filter::Tag(t));
        }
    }),
    ("filter-menu", |s| {
        ready(s);
        s.filter_combo.step(rune_kit::ComboboxEvent::Toggle { current: None });
    }),
    ("palette", |s| { ready(s); s.palette_open = true; }),
    ("palette-query", |s| { ready(s); s.palette_open = true; s.palette_query = rune::TextEdit::new("deseq"); s.palette_at = 1; }),
    ("help", |s| { ready(s); s.help_open = true; }),
    ("go", |s| { ready(s); s.g_pending = true; }),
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
        s.subject_combo.step(rune_kit::ComboboxEvent::Toggle { current: None });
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
    ("queue-held", |s| {
        (SCENES.iter().find(|(n, _)| *n == "queue").unwrap().1)(s);
        s.reading_queue.set_paused(false);
        let mut q = s.reading_queue.state();
        q.running = None;
        q.held = Some(("You've hit your session limit · resets 3:45pm".into(), std::time::Instant::now() + queue::HELD_FOR));
    }),
    ("home-base", |s| {
        // A made-up home base: reading one paper, another waiting.
        s.staged = true;
        let now = std::time::Instant::now();
        let ids: Vec<i64> = s.snap.papers.iter().map(|p| p.id).collect();
        s.snap.config.home_base = "homebase".into();
        s.settings_home = rune::TextEdit::new("homebase");
        s.home.reached = true;
        s.home.synced_at = papyrus_core::db::now() - 40;
        s.home.status.reader = "Claude (Opus 5.6, medium effort)".into();
        s.home.status.model = "claude-opus-5-6".into();
        s.home.status.effort = "medium".into();
        s.home.status.reading_settable = true;
        s.home.status.harness = "claude".into();
        let there = |harness: &str, installed| papyrus_core::homebase::ReaderThere { harness: harness.into(), model: String::new(), installed };
        s.home.status.readers = vec![there("claude", true), there("pi", false), there("codex", true)];
        s.home.status.papers = ids.len();
        if let Some((first, rest)) = ids.split_first() {
            s.home.queue.running = Some(queue::Running { id: *first, started: now - std::time::Duration::from_secs(75), model: "opus".into(), effort: "medium".into() });
            s.home.queue.waiting = rest.to_vec();
        }
        s.page = Page::Queue;
    }),
    ("twin", |s| {
        s.staged = true;
        if let Some(mut p) = s.snap.papers.iter().find(|p| p.authors.len() > 1).cloned() {
            s.select(p.id);
            (p.id, p.key, p.doi) = (9999, "preprint".into(), Some("10.1101/002832".into()));
            s.snap.papers.push(p);
            s.snap.indexes = Default::default();
            s.tab = Tab::Overview;
        }
    }),
    ("sending", |s| {
        (SCENES.iter().find(|(n, _)| *n == "home-base").unwrap().1)(s);
        s.home.syncing = true;
        s.home.adding = vec!["A genomic catalog of bacterial symbionts.pdf".into()];
        s.page = Page::Library;
        s.set_filter(Filter::All);
        s.paper_open = false;
    }),
    ("home-base-settings", |s| {
        (SCENES.iter().find(|(n, _)| *n == "home-base").unwrap().1)(s);
        s.page = Page::Settings;
    }),
    ("home-base-away", |s| {
        (SCENES.iter().find(|(n, _)| *n == "home-base").unwrap().1)(s);
        s.home.reached = false;
        s.home.error = Some("Couldn't reach the home base at http://homebase:7420: connection timed out. Is it on, and is Tailscale connected?".into());
        s.home.queue = Default::default();
        s.home.waiting = vec!["Add 10.1101/2024.01.02.573887".into(), "Tag li2013aligning #to-cite".into(), "Highlight in li2013aligning, p. 2".into()];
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
    ("ask-chat", |s| {
        let qa = |q: &str, a: Option<&str>| state::Qa { question: q.into(), answer: a.map(|a| Ok(a.into())) };
        s.chat = Some(state::Chat {
            generation: 1,
            path: Some(s.root.join("answers/which-methods-handle-few-replicates.md")),
            turns: vec![
                qa("Which methods handle few replicates?", Some("**DESeq2** shares information across genes, so that a dispersion can be estimated from two or three replicates [[love2014moderated]].\n\n- It shrinks each gene's dispersion toward a fitted trend.\n- It shrinks fold changes of genes with few counts.")),
                qa("How does it treat outliers?", None),
            ],
        });
        s.page = Page::Ask;
    }),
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
        let ids = Library::open(&s.root).and_then(|l| l.db.search("dispersion")).unwrap_or_default();
        s.set_hits(ids);
    }),
    ("drop", |s| s.drop_hover = true),
    ("feed", |s| s.page = Page::Feed),
    ("find", |s| {
        let f = |ident: &str, title: &str, authors: &str, date: &str, source: &str| papyrus_core::fetch::Found { ident: ident.into(), title: title.into(), authors: authors.into(), date: date.into(), source: source.into(), abstract_: String::new(), url: String::new(), cited: 0 };
        s.add = rune::TextEdit::new("moderated estimation of fold change");
        s.add_open = true;
        s.find = Some(state::Find {
            query: s.add.text.clone(),
            found: Some(Ok(vec![
                f("10.1186/s13059-014-0550-8", "Moderated estimation of fold change and dispersion for RNA-seq data with DESeq2", "Michael I. Love, Wolfgang Huber, Simon Anders", "2014-12-05", "Genome Biology"),
                f("10.1093/bioinformatics/btp053", "Testing significance relative to a fold-change threshold is a TREAT", "Davis J. McCarthy, Gordon K. Smyth", "2009-01-28", "Bioinformatics"),
                f("arXiv:1706.03762", "Attention Is All You Need", "Ashish Vaswani, Noam Shazeer, Niki Parmar, Jakob Uszkoreit, Llion Jones", "2017-06-12", "arXiv"),
            ])),
        });
    }),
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
        s.paper_open = false;
        s.selecting = true;
        let ids: Vec<i64> = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Ready).take(3).map(|p| p.id).collect();
        s.picked = ids;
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
    ("comparisons", |s| s.page = Page::Compare),
    ("row-menu", |s| {
        s.paper_open = false;
        s.row_menu = s.snap.papers.get(1).map(|p| (p.id, rune::PointerPress { x: 180.0, y: 300.0 }));
    }),
    // One screen at a time: with `--size 393x852`.
    ("phone-menu", |s| drop(s.menu.open())),
    ("phone-paper", |s| phone_paper(s, Tab::Overview)),
    ("phone-sections", |s| {
        phone_paper(s, Tab::Overview);
        s.sections_open = true;
    }),
    ("phone-methods", |s| phone_paper(s, Tab::Methods)),
    ("phone-pdf", |s| phone_paper(s, Tab::Pdf)),
    ("phone-pdf-find", |s| {
        phone_paper(s, Tab::Pdf);
        s.show_page(0);
        s.show_page(2);
        s.pdf_find = Some(rune::TextEdit::new("resistance"));
        s.pdf_find_changed();
    }),
    ("phone-pdf-contents", |s| {
        phone_paper(s, Tab::Pdf);
        s.contents_open = true;
    }),
    ("phone-figures", |s| phone_paper(s, Tab::Figures)),
    ("phone-reread", |s| {
        phone_paper(s, Tab::Overview);
        s.open_reread();
    }),
    ("phone-connect", |s| s.show_connect = true),
];

/// The first paper that has been read, open on a phone.
fn phone_paper(s: &mut App, tab: Tab) {
    if let Some(id) = s.snap.papers.iter().find(|p| p.status == papyrus_core::Status::Ready).map(|p| p.id) {
        s.open_paper(id);
        s.tab = tab;
    }
}

fn main() {
    // On Linux: ties the window and its notifications to the installed app and its icon.
    rune::set_app_id("app.papyrus.reader");
    let spec = AppSpec {
        fonts: theme::FONTS,
        families: (theme::FAMILY, theme::FAMILY),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(keys::on_key),
        scenes: SCENES,
        min_size: Some((900.0, 560.0)),
        ..AppSpec::new("Papyrus", (1360.0, 860.0), init, ui::view)
    };
    rune::App::new(spec)
        .compositor(reader_rune_view::PdfCompositor::new(|s: &App| &s.pdf))
        .on_open_url(phone::open_url)
        .on_visibility(phone::visibility)
        .run();
    reader_rune_view::gpu::settle();
}
