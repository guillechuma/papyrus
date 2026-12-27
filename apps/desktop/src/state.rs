//! The window's state and what the person can do to it.

use crate::worker::{Cmd, Ev, Snapshot, Worker};
use papyrus_core::{Paper, ReadState, Reference, Status, SummaryVersion};
use reader_rune_view::PdfView;
use papyrus_core::linked::Link;
use reader_rune_view::reader_core::{LinkTarget, PageLink, PageTheme};
use rune::{TextEdit, Tx};
use rune_kit::shell::PaneState;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Starred,
    NeedsPdf,
    Unread,
    /// Papers waiting for the person: no PDF, not read yet, or a reading that failed.
    Attention,
    Collection(i64),
    Tag(String),
    Reading(ReadState),
}

/// Claude can't go on with it alone.
pub fn needs_attention(p: &Paper) -> bool {
    matches!(p.status, Status::NeedsPdf | Status::Unread | Status::Failed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Library,
    Ask,
    Tags,
    Settings,
    Feed,
    Compare,
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Methods,
    Results,
    Figures,
    Pdf,
    Connections,
    Notes,
}

impl Tab {
    pub const ALL: [Tab; 7] = [Tab::Overview, Tab::Methods, Tab::Results, Tab::Figures, Tab::Pdf, Tab::Connections, Tab::Notes];
    pub const LABELS: [&'static str; 7] = ["Overview", "Methods", "Results", "Figures", "PDF", "Related", "Notes"];
    pub fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Added,
    Year,
    Title,
}

pub struct Qa {
    pub question: String,
    /// None while the agent is still working.
    pub answer: Option<Result<String, String>>,
}

/// The conversation on the Ask page.
#[derive(Default)]
pub struct Chat {
    /// Of its last question: tells its answer from one to a conversation left meanwhile.
    pub generation: u64,
    /// Where it is saved, from its first answer on.
    pub path: Option<PathBuf>,
    pub turns: Vec<Qa>,
}

impl Chat {
    pub fn waiting(&self) -> bool {
        self.turns.last().is_some_and(|t| t.answer.is_none())
    }
}

/// A comparison asked of Claude.
pub struct CompareRun {
    pub generation: u64,
    pub ids: Vec<i64>,
    pub focus: String,
    /// None while Claude works: the Markdown and where it was saved.
    pub result: Option<Result<(String, PathBuf), String>>,
}

/// The key of the PDF find bar's field.
pub const PDF_FIND: &str = "pdf-find-input";

/// A passage taken from the PDF, waiting for its comment.
pub struct HighlightDraft {
    pub paper: i64,
    pub page: usize,
    pub quote: String,
}

/// A search for a paper to add.
pub struct Find {
    pub query: String,
    /// None while looking.
    pub found: Option<Result<Vec<papyrus_core::fetch::Found>, String>>,
}

/// A link inside the PDF with the pointer on it.
pub struct PdfLink {
    pub at: crate::images::LinkAt,
    pub link: Link,
    /// When the pointer came to it, on the app's clock.
    pub since: f64,
    /// How the PDF stood then.
    view: ([f32; 2], f32, [f32; 4]),
}

pub struct App {
    pub root: PathBuf,
    pub snap: Snapshot,
    pub worker: Option<Worker>,
    /// A made-up state for a snapshot: no workers.
    pub staged: bool,
    /// How the home base stands, when there is one.
    pub home: papyrus_core::homebase::HomeState,
    /// When papers were last sent to the home base: they open when they arrive soon after.
    pub sent_at: f64,
    /// Papers waiting for Claude, shared with the worker.
    pub reading_queue: std::sync::Arc<crate::queue::Queue>,
    /// Why the library couldn't be opened.
    pub not_opened: Option<String>,
    pub sidebar: PaneState,
    /// The window's width, as last drawn.
    pub width: std::cell::Cell<f32>,
    /// While the window is too narrow for three panes: whether the sidebar was open before.
    pub sidebar_was: Option<bool>,
    pub page: Page,
    pub filter: Filter,
    pub sort: Sort,
    pub selected: Option<i64>,
    pub tab: Tab,
    pub search: TextEdit,
    pub search_gen: u64,
    /// Paper ID to relevance rank (None: no search).
    pub hits: Option<HashMap<i64, usize>>,
    /// Of the hits, those with some of the words only in the paper's own text.
    pub text_hits: HashSet<i64>,
    pub add: TextEdit,
    pub add_open: bool,
    /// Looking for a paper to add, in the list's place.
    pub find: Option<Find>,
    /// The latest search for one; answers to earlier ones are dropped.
    pub finding: u64,
    pub tag_edit: TextEdit,
    pub tag_adding: bool,
    /// Tags and collections show remove buttons only while editing.
    pub tags_editing: bool,
    /// Every tag shows, not only the first few.
    pub tags_all: bool,
    /// The paper's "more" menu.
    pub more_open: bool,
    pub sections_open: bool,
    pub collection_edit: TextEdit,
    pub collection_adding: bool,
    pub collection_menu: bool,
    pub notes: TextEdit,
    pub notes_for: Option<i64>,
    /// What the editor held when it was last loaded or saved: it differs once something is typed.
    pub notes_were: String,
    /// Notes sent to be saved, which snapshots made before that don't have yet.
    pub notes_sent: HashMap<i64, Sent>,
    /// What went wrong in the last sync, already said.
    pub home_trouble: Option<String>,
    pub question: TextEdit,
    /// The conversation open on the Ask page; without one, it lists those saved.
    pub chat: Option<Chat>,
    pub ask_gen: u64,
    pub rename_tag: Option<(String, TextEdit)>,
    pub settings_home: TextEdit,
    pub settings_claude: TextEdit,
    pub settings_pi_model: TextEdit,
    pub settings_pi_path: TextEdit,
    pub settings_codex_model: TextEdit,
    pub settings_codex_path: TextEdit,
    pub settings_email: TextEdit,
    pub settings_library: TextEdit,
    pub settings_watch: TextEdit,
    pub settings_proxy: TextEdit,
    /// References by paper, loaded when the Connections tab shows.
    pub refs: HashMap<i64, Result<Vec<Reference>, String>>,
    pub refs_loading: HashSet<i64>,
    /// Papers' figures, once loaded.
    pub figures: crate::images::Figures,
    pub figures_loading: HashSet<i64>,
    pub refs_all: bool,
    /// Earlier readings by paper, loaded when the read-again panel opens.
    pub history: HashMap<i64, Vec<SummaryVersion>>,
    pub reread_open: bool,
    pub reread_model: String,
    pub reread_effort: String,
    pub highlight_draft: Option<HighlightDraft>,
    pub highlight_note: TextEdit,
    pub editing_highlight: Option<(i64, TextEdit)>,
    /// Papers are being picked in the list, to compare or remove them.
    pub selecting: bool,
    pub picked: Vec<i64>,
    /// The paper in the list whose menu is open, and where.
    pub row_menu: Option<(i64, rune::PointerPress)>,
    /// Focus mode: the open paper alone in the window (F, Esc to leave).
    pub reading: bool,
    /// The phone's navigation sheet.
    pub menu: rune_kit::SheetState,
    /// Explicitly opened, rather than just selected in a split view. On phones and
    /// narrow desktops this determines whether the paper replaces the list.
    pub paper_open: bool,
    pub back_to: Option<Page>,
    pub nav: rune_kit::NavigationStackState<crate::phone::Screen>,
    /// Whether the window shows one screen at a time; the view says, from its size.
    pub compact: std::cell::Cell<bool>,
    /// How many of the PDF's tiles were ready at the last poll, and how many of them only in draft.
    pub pdf_tiles: (usize, usize),
    /// What is being looked for in the open PDF; `None` while its find bar is closed.
    pub pdf_find: Option<TextEdit>,
    /// The panel with the PDF's sections and tables; what the last PDF it showed holds, and the
    /// paper whose PDF is being read for it.
    pub contents_open: bool,
    pub contents: Option<(i64, Result<papyrus_core::contents::Contents, String>)>,
    contents_loading: Option<i64>,
    /// Has the window poll again.
    pub wake: Option<rune::Waker>,
    /// Whether the app is showing dark, as of the last frame.
    pub dark: std::cell::Cell<bool>,
    /// The first screen of a phone with no home base, for snapshots of it.
    pub show_connect: bool,
    /// "Go to anything" (⌘P): its query and the highlighted row.
    pub palette_open: bool,
    pub palette_query: TextEdit,
    pub palette_at: usize,
    /// The keyboard shortcuts sheet (?).
    pub help_open: bool,
    /// `g` was pressed; the next key says where to go.
    pub g_pending: bool,
    /// The Following page's item the keys act on.
    pub feed_at: Option<i64>,
    /// Whether a usage limit was holding the queue when last looked at.
    pub was_held: bool,
    /// The figure shown filling the window (its index on the Figures tab), and its zoom.
    pub figure_open: Option<usize>,
    pub zoom: rune_kit::ImageZoom,
    /// Viewports can unmount when going from two panes to one and back.
    pub list_scroll: std::rc::Rc<std::cell::Cell<f32>>,
    pub detail_scroll: std::rc::Rc<std::cell::Cell<(Option<(i64, Tab)>, f32)>>,
    /// The paper and tab last shown, and how far down each of its tabs was.
    pub tab_shown: Option<(i64, Tab)>,
    pub tab_scrolls: [f32; 7],
    /// A scroll position to go back to once the page is laid out.
    pub scroll_back: Option<f32>,
    /// A PDF page to go back to once the viewer is ready, and when to give up on it.
    pub pdf_back: Option<(usize, f64)>,
    /// Whether to keep where you were (off in headless runs), what was last written, and when
    /// the next write is due.
    pub place_on: bool,
    /// Whether this run may post system notifications (not headless ones).
    pub alerts_on: bool,
    /// Papers whose notification was clicked, by key, waiting to be opened.
    pub alert_clicks: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    pub place_saved: Option<crate::place::Place>,
    pub place_due: Option<f64>,
    /// The link the pointer is on in a digest: its URL, where it is, and since when.
    pub link_hover: Option<(String, [f32; 4], f64)>,
    /// The link inside the PDF under the pointer, and what those lead to.
    pub pdf_link: Option<PdfLink>,
    pub pdf_links: crate::images::Links,
    pub pdf_link_loading: Option<crate::images::LinkAt>,
    /// A cached None is an unavailable page, not another request on every poll.
    pub page_previews: crate::images::Previews,
    preview_loading: Option<(i64, usize)>,
    /// A removal waiting out its Undo.
    pub undo: Option<crate::undo::Pending>,
    /// Exports include notes, highlights, stars and reading status.
    pub export_personal: bool,
    pub compare_focus: TextEdit,
    pub compare_gen: u64,
    pub compare: Option<CompareRun>,
    pub feed_query: TextEdit,
    /// arXiv, preprints, PubMed.
    pub feed_sources: [bool; 3],
    /// A bioRxiv subject to follow whole (an index in `BIORXIV_SUBJECTS`), and its menu.
    pub feed_subject: Option<usize>,
    pub subject_combo: rune_kit::ComboboxState,
    /// The list's filter menu: reading status and tags.
    pub filter_combo: rune_kit::ComboboxState,
    pub feeds_checking: bool,
    pub progress: HashMap<i64, String>,
    pub toast: Option<(String, bool)>,
    pub toast_until: f64,
    pub pdf: PdfView,
    pub pdf_touch: crate::touch::PdfTouch,
    /// Renders LaTeX in Markdown off the UI thread.
    pub math: rune_kit::math::Client,
    pub pdf_for: Option<i64>,
    /// Papers whose files the home base couldn't send, and why.
    pub files_failed: HashMap<i64, String>,
    pub drop_hover: bool,
    pub now: f64,
}

/// A paper's notes on their way to the library.
pub struct Sent {
    pub text: String,
    /// The notes they were typed over.
    pub base: String,
    pub failed: bool,
}

impl App {
    pub fn new(root: PathBuf, snap: Snapshot) -> App {
        let c = snap.config.clone();
        let selected = snap.papers.first().map(|p| p.id);
        App {
            root,
            snap,
            worker: None,
            staged: false,
            home: Default::default(),
            sent_at: f64::MIN,
            reading_queue: crate::queue::Queue::new(),
            not_opened: None,
            sidebar: PaneState::new(248.0).range(200.0, 360.0),
            width: std::cell::Cell::new(f32::INFINITY),
            sidebar_was: None,
            page: Page::Library,
            filter: Filter::All,
            sort: Sort::Added,
            selected,
            tab: Tab::Overview,
            search: TextEdit::new(""),
            search_gen: 0,
            hits: None,
            text_hits: HashSet::new(),
            add: TextEdit::new(""),
            add_open: false,
            find: None,
            finding: 0,
            tag_edit: TextEdit::new(""),
            tag_adding: false,
            tags_editing: false,
            tags_all: false,
            more_open: false,
            sections_open: false,
            collection_edit: TextEdit::new(""),
            collection_adding: false,
            collection_menu: false,
            notes: TextEdit::new(""),
            notes_for: None,
            notes_were: String::new(),
            notes_sent: HashMap::new(),
            home_trouble: None,
            question: TextEdit::new(""),
            chat: None,
            ask_gen: 0,
            rename_tag: None,
            settings_home: TextEdit::new(c.home_base),
            settings_claude: TextEdit::new(c.claude_path),
            settings_pi_model: TextEdit::new(c.pi_model),
            settings_pi_path: TextEdit::new(c.pi_path),
            settings_codex_model: TextEdit::new(c.codex_model),
            settings_codex_path: TextEdit::new(c.codex_path),
            settings_email: TextEdit::new(c.contact_email),
            settings_library: TextEdit::new(c.library),
            settings_watch: TextEdit::new(c.watch_folder),
            settings_proxy: TextEdit::new(c.library_proxy.clone()),
            refs: HashMap::new(),
            refs_loading: HashSet::new(),
            figures: crate::images::Figures::figures(),
            figures_loading: HashSet::new(),
            refs_all: false,
            history: HashMap::new(),
            reread_open: false,
            reread_model: String::new(),
            reread_effort: String::new(),
            highlight_draft: None,
            highlight_note: TextEdit::new(""),
            editing_highlight: None,
            selecting: false,
            picked: Vec::new(),
            row_menu: None,
            reading: false,
            menu: crate::phone::menu_sheet(),
            paper_open: false,
            back_to: None,
            nav: crate::phone::first_screens(),
            compact: Default::default(),
            pdf_tiles: (0, 0),
            pdf_find: None,
            contents_open: false,
            contents: None,
            contents_loading: None,
            wake: None,
            dark: std::cell::Cell::new(false),
            show_connect: false,
            palette_open: false,
            palette_query: TextEdit::new(""),
            palette_at: 0,
            help_open: false,
            g_pending: false,
            feed_at: None,
            was_held: false,
            undo: None,
            link_hover: None,
            pdf_link: None,
            pdf_links: crate::images::Links::links(),
            pdf_link_loading: None,
            list_scroll: Default::default(),
            detail_scroll: Default::default(),
            tab_shown: None,
            tab_scrolls: [0.0; 7],
            figure_open: None,
            zoom: rune_kit::ImageZoom::new(),
            scroll_back: None,
            pdf_back: None,
            place_on: false,
            alerts_on: false,
            alert_clicks: Default::default(),
            place_saved: None,
            place_due: None,
            page_previews: crate::images::Previews::previews(),
            preview_loading: None,
            export_personal: true,
            compare_focus: TextEdit::new(""),
            compare_gen: 0,
            compare: None,
            feed_query: TextEdit::new(""),
            feed_sources: [true, true, false],
            feed_subject: None,
            subject_combo: rune_kit::ComboboxState::default(),
            filter_combo: rune_kit::ComboboxState::default(),
            feeds_checking: false,
            progress: HashMap::new(),
            toast: None,
            toast_until: 0.0,
            pdf: PdfView::new(),
            pdf_touch: Default::default(),
            math: rune_kit::math::Client::default(),
            pdf_for: None,
            files_failed: HashMap::new(),
            drop_hover: false,
            now: 0.0,
        }
    }

    /// The reading queue as it stands: the home base's, when there is one.
    pub fn queue(&self) -> crate::queue::View {
        if self.on_home_base() { self.home.queue.clone() } else { self.reading_queue.view() }
    }

    pub fn send(&self, c: Cmd) {
        if let Some(w) = &self.worker {
            w.send(c);
        }
    }

    pub fn paper(&self, id: i64) -> Option<&Paper> {
        self.snap.papers.get(self.snap.position(id)?)
    }

    pub fn selected_paper(&self) -> Option<&Paper> {
        self.selected.and_then(|id| self.paper(id))
    }

    pub fn by_key(&self, key: &str) -> Option<&Paper> {
        self.snap.by_key(key)
    }

    pub fn notify(&mut self, msg: impl Into<String>, error: bool) {
        self.toast = Some((msg.into(), error));
        self.toast_until = self.now + if error { 8.0 } else { 4.0 };
    }

    pub fn set_hits(&mut self, hits: Vec<papyrus_core::db::Hit>) {
        self.text_hits = hits.iter().filter(|h| h.in_text).map(|h| h.id).collect();
        self.hits = Some(hits.into_iter().enumerate().map(|(rank, h)| (h.id, rank)).collect());
    }

    /// Papers the list shows: the filter, then the search, then the sort.
    pub fn visible(&self) -> Vec<&Paper> {
        let collection = match &self.filter {
            Filter::Collection(id) => self.snap.collections.iter().find(|c| c.id == *id),
            _ => None,
        };
        let keep = |p: &&Paper| match &self.filter {
            Filter::All => true,
            Filter::Starred => p.starred,
            Filter::NeedsPdf => p.status == Status::NeedsPdf,
            Filter::Unread => p.status == Status::Unread,
            Filter::Attention => needs_attention(p),
            Filter::Collection(_) => collection.is_some_and(|c| p.collections.contains(&c.name)),
            Filter::Tag(t) => p.tags.contains(t),
            Filter::Reading(r) => p.read_state == *r,
        };
        if let Some(hits) = &self.hits {
            // Join in one pass, even when a broad query matches the entire library.
            let mut ranked = vec![None; hits.len()];
            for p in &self.snap.papers {
                if let Some(&rank) = hits.get(&p.id) && keep(&p) {
                    ranked[rank] = Some(p);
                }
            }
            return ranked.into_iter().flatten().collect();
        }
        let mut v: Vec<&Paper> = self.snap.papers.iter().filter(keep).collect();
        match self.sort {
            Sort::Added => {}
            Sort::Year => v.sort_by_key(|p| std::cmp::Reverse(p.year.unwrap_or(0))),
            Sort::Title => v.sort_by_cached_key(|p| p.display_title().to_lowercase()),
        }
        v
    }

    pub fn filter_title(&self) -> String {
        match &self.filter {
            Filter::All => "All papers".into(),
            Filter::Starred => "Starred".into(),
            Filter::NeedsPdf => "Needs PDF".into(),
            Filter::Unread => "Not read yet".into(),
            Filter::Attention => "Needs attention".into(),
            Filter::Collection(c) => self.snap.collections.iter().find(|x| x.id == *c).map(|c| c.name.clone()).unwrap_or_default(),
            Filter::Tag(t) => format!("#{t}"),
            Filter::Reading(r) => r.label().into(),
        }
    }

    pub fn set_filter(&mut self, f: Filter) {
        self.go(Page::Library);
        self.filter = f;
        self.list_scroll.set(0.0);
        let papers = self.visible();
        if let Some(first) = papers.first() && !papers.iter().any(|p| Some(p.id) == self.selected) {
            self.select(first.id);
        }
    }

    /// Enter or leave reading mode. It fills the app's window, not the screen: the window keeps
    /// its size and place.
    pub fn set_reading(&mut self, on: bool) {
        self.reading = on && self.page == Page::Library && self.selected.is_some();
        if self.reading {
            self.paper_open = true;
        }
    }

    pub fn show_tab(&mut self, tab: Tab) {
        self.page = Page::Library;
        self.save_notes();
        self.sections_open = false;
        self.paper_open = true;
        self.tab = tab;
    }

    pub fn select(&mut self, id: i64) {
        self.page = Page::Library;
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.tag_adding = false;
            self.tags_editing = false;
            self.more_open = false;
            self.sections_open = false;
            self.collection_menu = false;
            self.reread_open = false;
            self.refs_all = false;
            self.tags_all = false;
            self.figure_open = None;
            self.highlight_draft = None;
            self.editing_highlight = None;
            self.load_notes();
        }
    }

    pub fn open_key(&mut self, key: &str) {
        if let Some(id) = self.by_key(key).map(|p| p.id) {
            if !self.visible().iter().any(|p| p.id == id) {
                self.filter = Filter::All;
                self.search = TextEdit::new("");
                self.search_changed();
            }
            self.open_paper(id);
            self.tab = Tab::Overview;
        }
    }

    /// Show the selected paper's notes in the editor, saving first what was typed there.
    pub fn load_notes(&mut self) {
        self.save_notes();
        let text = self.selected_paper().map(|p| p.user_notes.clone()).unwrap_or_default();
        self.notes_were = text.clone();
        self.notes = TextEdit::new(text);
        self.notes_for = self.selected;
    }

    /// Save what was typed in the notes editor, if anything was, and try again what could not be
    /// saved before.
    pub fn save_notes(&mut self) {
        let mut again = Vec::new();
        for (id, s) in self.notes_sent.iter_mut().filter(|(_, s)| s.failed) {
            s.failed = false;
            again.push(Cmd::SaveNotes(*id, s.text.clone(), s.base.clone()));
        }
        again.into_iter().for_each(|c| self.send(c));
        let Some(id) = self.notes_for.filter(|_| self.notes.text != self.notes_were) else { return };
        let text = self.notes.text.clone();
        let Some(p) = self.snap.papers.iter_mut().find(|p| p.id == id) else { return };
        p.user_notes = text.clone();
        let base = std::mem::replace(&mut self.notes_were, text.clone());
        self.notes_sent.insert(id, Sent { text: text.clone(), base: base.clone(), failed: false });
        self.send(Cmd::SaveNotes(id, text, base));
    }

    pub fn submit_add(&mut self) {
        let text = self.add.text.trim().to_string();
        if text.is_empty() || !self.can_add() {
            return;
        }
        let inputs = match papyrus_core::fetch::typed(&text) {
            papyrus_core::fetch::Typed::Add(inputs) => inputs,
            papyrus_core::fetch::Typed::Find(query) => {
                self.finding += 1;
                self.send(Cmd::Find(self.finding, query.clone()));
                self.find = Some(Find { query, found: None });
                return;
            }
        };
        self.send(Cmd::Add(inputs));
        self.close_find();
    }

    /// Add a paper the search found, and go back to the list.
    pub fn add_found(&mut self, ident: String) {
        self.send(Cmd::Add(vec![ident]));
        self.close_find();
    }

    /// Done adding: empty the box and put the papers back in the list.
    pub fn close_find(&mut self) {
        self.find = None;
        self.add = TextEdit::new("");
        self.add_open = false;
    }

    /// The library's copy of a paper a search found.
    pub fn have(&self, f: &papyrus_core::fetch::Found) -> Option<i64> {
        let doi = match papyrus_core::fetch::parse_input(&f.ident) {
            Ok(papyrus_core::fetch::Input::Arxiv(id)) => format!("10.48550/arXiv.{id}"),
            _ => f.ident.clone(),
        };
        self.snap.papers.iter().find(|p| p.doi.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(&doi))).map(|p| p.id)
    }

    pub fn add_files(&mut self, paths: &[PathBuf]) {
        if !self.can_add() {
            return;
        }
        let is = |p: &PathBuf, ext: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
        let exports: Vec<&PathBuf> = paths.iter().filter(|p| is(p, papyrus_core::archive::EXTENSION) || papyrus_core::bibimport::is_reference_file(p)).collect();
        let pdfs: Vec<String> = paths.iter().filter(|p| is(p, "pdf")).map(|p| p.display().to_string()).collect();
        if pdfs.is_empty() && exports.is_empty() {
            self.notify("Papyrus takes PDFs, .papyrus exports, and BibTeX or RIS files", true);
            return;
        }
        for path in exports {
            self.import_file(path.clone());
        }
        if !pdfs.is_empty() {
            self.send(Cmd::Add(pdfs));
        }
    }

    /// Ask where to save, then export `ids` (None: the whole library) under a suggested name.
    pub fn export(&mut self, ids: Option<Vec<i64>>, name: &str, tx: &mut Tx) {
        let ext = papyrus_core::archive::EXTENSION;
        let opts = rune::FileDialogOptions {
            title: "Export papers".into(),
            file_name: Some(format!("{name}.{ext}")),
            filters: vec![("Papyrus export".into(), vec![ext.into()])],
            ..rune::FileDialogOptions::default()
        };
        tx.save_file(opts, move |s: &mut App, r, _: &mut Tx| {
            if let Ok(Some(mut path)) = r {
                if path.extension().is_none() {
                    path.set_extension(ext);
                }
                s.notify("Exporting…", false);
                let personal = s.export_personal;
                s.send(Cmd::Export(ids, path, personal));
            }
        });
    }

    /// Ask for a `.papyrus` export, or a BibTeX or RIS file, and bring it into the library.
    pub fn import_dialog(&mut self, tx: &mut Tx) {
        let opts = rune::FileDialogOptions {
            title: "Import papers".into(),
            filters: vec![
                ("Papyrus export, BibTeX or RIS".into(), vec![papyrus_core::archive::EXTENSION.into(), "bib".into(), "ris".into()]),
                ("Papyrus export".into(), vec![papyrus_core::archive::EXTENSION.into()]),
                ("BibTeX or RIS (Zotero, Mendeley, EndNote…)".into(), vec!["bib".into(), "ris".into()]),
            ],
            ..rune::FileDialogOptions::default()
        };
        tx.open_file(opts, |s: &mut App, r, _: &mut Tx| {
            if let Ok(Some(path)) = r {
                s.import_file(path);
            }
        });
    }

    pub fn import_file(&mut self, path: PathBuf) {
        self.notify("Importing…", false);
        self.send(Cmd::Import(path));
    }

    /// The words of the search, while it shows results, to mark where they appear.
    pub fn search_terms(&self) -> Vec<String> {
        if self.hits.is_some() { crate::theme::terms(&self.search.text) } else { Vec::new() }
    }

    pub fn search_changed(&mut self) {
        self.list_scroll.set(0.0);
        let q = self.search.text.trim().to_string();
        self.search_gen += 1;
        if q.is_empty() {
            self.hits = None;
            self.text_hits.clear();
        } else {
            self.send(Cmd::Search(self.search_gen, q));
        }
    }

    pub fn ask(&mut self) {
        let q = self.question.text.trim().to_string();
        if q.is_empty() {
            return;
        }
        if self.chat.as_ref().is_some_and(Chat::waiting) {
            self.notify("Wait for this answer, or start a new question", false);
            return;
        }
        self.question = TextEdit::new("");
        self.ask_gen += 1;
        let chat = self.chat.get_or_insert_default();
        // A question that got no answer makes way for the next one.
        chat.turns.retain(|t| matches!(t.answer, Some(Ok(_))));
        let earlier = chat.turns.iter().filter_map(|t| Some(papyrus_core::Turn { question: t.question.clone(), answer: t.answer.as_ref()?.as_ref().ok()?.clone() })).collect();
        chat.generation = self.ask_gen;
        chat.turns.push(Qa { question: q.clone(), answer: None });
        let to = chat.path.clone();
        self.send(Cmd::Ask(self.ask_gen, q, earlier, to));
    }

    /// Show a saved conversation, to read or go on with.
    pub fn open_chat(&mut self, c: &papyrus_core::Conversation) {
        let turns = c.turns.iter().map(|t| Qa { question: t.question.clone(), answer: Some(Ok(t.answer.clone())) }).collect();
        // No question has this generation, so no answer still to come ends up here.
        self.chat = Some(Chat { generation: 0, path: Some(c.path.clone()), turns });
        self.page = Page::Ask;
    }

    pub fn save_settings(&mut self) {
        let mut c = self.snap.config.clone();
        c.claude_path = self.settings_claude.text.trim().to_string();
        c.pi_model = self.settings_pi_model.text.trim().to_string();
        c.pi_path = self.settings_pi_path.text.trim().to_string();
        c.codex_model = self.settings_codex_model.text.trim().to_string();
        c.codex_path = self.settings_codex_path.text.trim().to_string();
        c.contact_email = self.settings_email.text.trim().to_string();
        c.watch_folder = self.settings_watch.text.trim().to_string();
        c.library_proxy = self.settings_proxy.text.trim().to_string();
        self.snap.config = c.clone();
        self.send(Cmd::SaveConfig(c));
        self.notify("Settings saved", false);
    }

    /// Save what was typed in Settings, if anything was. The library folder and the home base have
    /// buttons of their own: half typed, they must not take effect.
    pub fn save_typed(&mut self) {
        let c = &self.snap.config;
        let same = [
            (&self.settings_claude, &c.claude_path),
            (&self.settings_pi_model, &c.pi_model),
            (&self.settings_pi_path, &c.pi_path),
            (&self.settings_codex_model, &c.codex_model),
            (&self.settings_codex_path, &c.codex_path),
            (&self.settings_email, &c.contact_email),
            (&self.settings_watch, &c.watch_folder),
            (&self.settings_proxy, &c.library_proxy),
        ]
        .iter()
        .all(|(typed, saved)| typed.text.trim() == saved.trim());
        if !same {
            self.save_settings();
        }
    }

    /// The library folder typed in Settings.
    pub fn save_library_folder(&mut self) {
        self.snap.config.library = self.settings_library.text.trim().to_string();
        self.save_settings();
        self.notify("Saved. Restart Papyrus to open that library.", false);
    }

    /// The home base typed in Settings, with everything else there. Only on asking: picking a
    /// model must not join a home base whose name is half typed.
    pub fn save_home_base(&mut self) {
        let name = self.settings_home.text.trim().to_string();
        if name != self.snap.config.home_base.trim() {
            self.home = Default::default();
            self.progress.clear();
            self.snap.config.home_base = name;
        }
        self.save_settings();
    }

    /// The reader picked in Settings, here or for the home base: saved right away.
    pub fn pick_harness(&mut self, h: papyrus_core::Harness) {
        if self.on_home_base() {
            let there = self.home.status.readers.iter().find(|r| r.harness == h.as_str()).cloned();
            let Some(there) = there.filter(|r| r.installed) else {
                self.notify(format!("{} isn't installed on the home base", h.program()), true);
                return;
            };
            if h != self.reading_harness() {
                self.set_reading_to(|r| (r.harness, r.model) = (there.harness, there.model));
            }
            return;
        }
        self.snap.config.harness = h.as_str().to_string();
        self.save_settings();
    }

    /// Who reads papers, as people see it in a sentence: "Claude", "pi".
    pub fn reader(&self) -> &'static str {
        self.reading_harness().name()
    }

    /// Called when the window's width changes: one too narrow for three panes puts the sidebar away, and brings
    /// it back once it is wide again. It can still be opened by hand meanwhile.
    pub fn keep_sidebar(&mut self, width: f32) {
        // Give the list and paper room even when the sidebar was dragged wider.
        let narrow = width < (self.sidebar.width() + 1040.0).max(1300.0);
        match (narrow, self.sidebar_was) {
            (true, None) => {
                self.sidebar_was = Some(self.sidebar.is_open());
                self.sidebar.set_open(false);
            }
            (false, Some(open)) => {
                self.sidebar_was = None;
                self.sidebar.set_open(open || self.sidebar.is_open());
            }
            _ => {}
        }
    }

    /// What edits a paper opens under its title, which the PDF has no room for.
    pub fn leave_pdf(&mut self) {
        if self.tab == Tab::Pdf {
            self.tab = Tab::Overview;
        }
    }

    /// Open the read-again panel with the current settings picked.
    pub fn open_reread(&mut self) {
        self.reread_open = !self.reread_open;
        if self.reread_open {
            self.leave_pdf();
            (self.reread_model, self.reread_effort) = self.reading_defaults();
            if let Some(id) = self.selected {
                self.send(crate::worker::Cmd::LoadHistory(id));
            }
        }
    }

    pub fn reread(&mut self) {
        if let Some(id) = self.selected {
            self.send(Cmd::Reread(id, self.reread_model.clone(), self.reread_effort.clone()));
            self.progress.insert(id, "Waiting to be read again".into());
            self.reread_open = false;
        }
    }

    /// Take the PDF's selected passage as a highlight draft.
    pub fn capture_highlight(&mut self) -> bool {
        let Some(id) = self.selected else { return false };
        let quote = self.pdf.selected_text().map(|t| papyrus_core::extract::join_soft_hyphens(&t.split_whitespace().collect::<Vec<_>>().join(" "))).filter(|t| !t.is_empty());
        let Some(quote) = quote else {
            self.notify("Select a passage in the PDF first, then highlight it", true);
            return false;
        };
        let page = self.pdf.selection().map_or(self.pdf.current_page(), |s| s.anchor_start.page.min(s.focus.page));
        self.highlight_draft = Some(HighlightDraft { paper: id, page, quote });
        self.highlight_note = TextEdit::new("");
        true
    }

    pub fn save_highlight(&mut self) {
        if let Some(d) = self.highlight_draft.take() {
            self.send(Cmd::AddHighlight(d.paper, d.page, d.quote, self.highlight_note.text.trim().to_string()));
            self.pdf.clear_selection();
            self.notify(format!("Highlight saved (p. {})", d.page + 1), false);
        }
    }

    /// Open the PDF tab at a page (zero-based), as a `[p. N]` reference asks.
    pub fn show_page(&mut self, page: usize) {
        self.save_notes();
        self.tab = Tab::Pdf;
        self.open_pdf_at(page);
    }

    /// Bring the open paper's PDF to a page. One only just opened has nowhere to go back to.
    fn open_pdf_at(&mut self, page: usize) {
        let fresh = self.pdf_for != self.selected;
        self.sync_pdf();
        self.pdf.go_to_page(page);
        if fresh {
            self.forget_pdf_places();
        }
    }

    /// Nowhere to go back to in the PDF: it was brought to a page, not left for another.
    pub fn forget_pdf_places(&mut self) {
        self.pdf.view_mut().nav.history.clear();
    }

    /// Whether the open paper's PDF is on screen, to look for words in.
    pub fn pdf_shows(&self) -> bool {
        self.page == Page::Library && self.tab == Tab::Pdf && (self.paper_open || !self.compact.get()) && self.pdf_for.is_some() && self.pdf_for == self.selected && self.pdf.page_count() > 0
    }

    /// Open the PDF's find bar, or go to its field with the words there picked, to type others.
    pub fn open_pdf_find(&mut self, tx: &mut Tx) {
        if self.pdf_find.is_none() {
            self.pdf_find = Some(TextEdit::new(""));
        }
        tx.focus(PDF_FIND, true);
    }

    /// Look for what the find bar says; the viewer goes to the first place it is in.
    pub fn pdf_find_changed(&mut self) {
        match self.pdf_find.as_ref().map(|f| f.text.trim().to_string()).filter(|q| !q.is_empty()) {
            Some(q) => self.pdf.search(q),
            None => self.pdf.clear_search(),
        }
    }

    pub fn step_pdf_find(&mut self, forward: bool) {
        if forward { self.pdf.next_match() } else { self.pdf.prev_match() }
    }

    /// Close the find bar and its marks. The keys go to the PDF again.
    pub fn close_pdf_find(&mut self, tx: &mut Tx) {
        self.pdf_find = None;
        self.pdf.clear_search();
        tx.focus("pdf-view-viewport", false);
    }

    /// Read what the open PDF holds, once its panel shows and the PDF is here.
    pub fn keep_contents(&mut self) {
        // On a phone the list is in the PDF's place: left behind, it would be there instead of the PDF.
        if self.compact.get() && (self.tab != Tab::Pdf || !self.paper_open) {
            self.contents_open = false;
        }
        if !self.contents_open || !self.pdf_shows() {
            return;
        }
        if let Some(id) = self.selected.filter(|id| self.contents_loading != Some(*id) && self.contents.as_ref().is_none_or(|(had, _)| had != id)) {
            self.contents_loading = Some(id);
            self.send(Cmd::LoadContents(id));
        }
    }

    /// The open paper's contents, once they are read.
    pub fn contents_of_selected(&self) -> Option<&Result<papyrus_core::contents::Contents, String>> {
        self.contents.as_ref().filter(|(id, _)| Some(*id) == self.selected).map(|(_, r)| r)
    }

    /// Go to a section or a table in the PDF, a little above it. On a phone the list was in its place.
    pub fn go_to_place(&mut self, page: usize, top: Option<f32>) {
        self.pdf.go_to_page_top(page, top.map(|t| (t - 8.0).max(0.0)));
        if self.compact.get() {
            self.contents_open = false;
        }
    }

    pub fn copy_table(&mut self, i: usize, tx: &mut Tx) {
        let Some(Ok(c)) = self.contents_of_selected() else { return };
        let Some(t) = c.tables.get(i) else { return };
        let (csv, said) = (t.csv(), format!("Copied {} as CSV: {} × {} cells. Check it against the PDF", t.label, t.rows.len(), t.columns()));
        tx.copy(csv);
        self.notify(said, false);
    }

    /// What the find bar says of its search.
    pub fn pdf_find_says(&self) -> String {
        if self.pdf_find.as_ref().is_none_or(|f| f.text.trim().is_empty()) {
            return String::new();
        }
        match (self.pdf.search_matches(), self.pdf.search_position()) {
            (0, _) if self.pdf.search_done() => "Not found".into(),
            (0, _) => "Searching…".into(),
            (n, Some(i)) => format!("{} of {n}", i + 1),
            (n, None) => format!("{n}"),
        }
    }

    /// Show a highlight in the PDF: its page, with the passage found.
    pub fn show_highlight(&mut self, page: usize, quote: &str) {
        self.tab = Tab::Pdf;
        self.open_pdf_at(page);
        self.pdf_find = None;
        // Search for the start of the passage: long quotes span lines the search can't cross.
        let probe: String = quote.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
        self.pdf.search(probe);
    }

    /// Start or stop picking papers in the list. Each time starts with none picked: what was picked
    /// a while ago should not be removed with the rest.
    pub fn set_selecting(&mut self, on: bool) {
        self.selecting = on;
        self.picked.clear();
    }

    /// Remove the picked papers, and stop picking.
    pub fn remove_picked(&mut self) {
        if !self.picked.is_empty() {
            let ids = std::mem::take(&mut self.picked);
            self.set_selecting(false);
            self.remove_papers(ids);
        }
    }

    pub fn toggle_picked(&mut self, id: i64) {
        if let Some(i) = self.picked.iter().position(|x| *x == id) {
            self.picked.remove(i);
        } else {
            self.picked.push(id);
        }
    }

    pub fn start_compare(&mut self) {
        let ids = self.picked.clone();
        if ids.len() < 2 {
            self.notify("Pick at least two papers to compare", true);
            return;
        }
        if let Some(p) = ids.iter().filter_map(|id| self.paper(*id)).find(|p| p.status != Status::Ready) {
            self.notify(format!("“{}” hasn't been read yet", p.display_title()), true);
            return;
        }
        self.compare_gen += 1;
        let focus = self.compare_focus.text.trim().to_string();
        self.send(Cmd::Compare(self.compare_gen, ids.clone(), focus.clone()));
        self.compare = Some(CompareRun { generation: self.compare_gen, ids, focus, result: None });
        self.set_selecting(false);
        self.page = Page::Compare;
    }

    /// Show a saved comparison.
    pub fn open_comparison(&mut self, c: &papyrus_core::Comparison) {
        let ids = c.papers.iter().filter_map(|k| self.by_key(k)).map(|p| p.id).collect();
        // No run has this generation, so none still under way ends up here.
        self.compare = Some(CompareRun { generation: 0, ids, focus: c.focus.clone(), result: Some(Ok((c.text.clone(), c.path.clone()))) });
        self.page = Page::Compare;
    }

    pub fn follow(&mut self, query: &str) {
        let q = query.trim();
        // Everything new in a bioRxiv subject, narrowed by the words if any.
        if let Some(i) = self.feed_subject.take() {
            let subject = papyrus_core::fetch::BIORXIV_SUBJECTS[i];
            let name = papyrus_core::fetch::subject_feed_name(subject, q);
            self.send(Cmd::AddFeed(name.clone(), vec![format!("biorxiv:{subject}")]));
            self.feeds_checking = true;
            self.feed_query = TextEdit::new("");
            self.notify(format!("Following “{name}”: looking for papers…"), false);
            return;
        }
        if q.is_empty() {
            return;
        }
        let names = ["arxiv", "preprints", "pubmed"];
        let mut sources: Vec<String> = names.iter().zip(self.feed_sources).filter(|(_, on)| *on).map(|(n, _)| n.to_string()).collect();
        if sources.is_empty() {
            sources = vec!["arxiv".into(), "preprints".into()];
        }
        self.send(Cmd::AddFeed(q.to_string(), sources));
        self.feeds_checking = true;
        self.feed_query = TextEdit::new("");
        self.notify(format!("Following “{q}”: looking for papers…"), false);
    }

    /// The Following page's items shown, in order.
    pub fn show_feed(&self, topic: Option<i64>, page: usize) {
        self.send(Cmd::ShowFeed(crate::worker::FeedQuery { topic, page }));
    }

    pub fn feed_visible(&self) -> &[papyrus_core::FeedItem] {
        &self.snap.feed.items
    }

    pub fn unseen_feed_items(&self) -> usize {
        self.snap.feeds.iter().map(|f| f.unseen).sum()
    }

    /// Drain the workers' answers. True when anything changed.
    pub fn drain(&mut self) -> bool {
        let Some(w) = &self.worker else { return false };
        let evs: Vec<Ev> = w.rx.try_iter().collect();
        if evs.is_empty() {
            return false;
        }
        for ev in evs {
            match ev {
                Ev::Files(id, r) => match r {
                    Ok(()) => {
                        // The viewer looks again.
                        if self.pdf_for == Some(id) {
                            self.pdf_for = None;
                            self.contents = None;
                            self.contents_loading = None;
                        }
                        self.invalidate_images(id);
                    }
                    Err(e) => {
                        self.files_failed.insert(id, e);
                    }
                },
                Ev::FeedPage(page) => {
                    self.feed_at = None;
                    self.snap.feed = page;
                    self.hide_removed_feed_items();
                }
                Ev::Personal(edit) => {
                    let Some(i) = self.snap.position(edit.id) else { continue };
                    let p = &mut self.snap.papers[i];
                    p.starred = edit.starred;
                    p.read_state = edit.read_state;
                    p.updated_at = edit.updated_at;
                    // A more recent save may still be queued. A merge can also return
                    // different text from what we sent; show it unless the user kept typing.
                    if !self.notes_sent.contains_key(&edit.id) {
                        p.user_notes = edit.notes;
                        if self.notes_for == Some(edit.id) && self.notes.text == self.notes_were && self.notes_were != p.user_notes {
                            self.load_notes();
                        }
                    }
                    if !self.search.text.trim().is_empty() {
                        self.search_changed();
                    }
                }
                Ev::Snapshot(s) => {
                    let first_load = self.snap.papers.is_empty();
                    // Which references are in the library changes as papers come and go.
                    if s.papers.len() != self.snap.papers.len() {
                        self.refs.clear();
                    }
                    let old = std::mem::replace(&mut self.snap, s);
                    let mut sent = std::mem::take(&mut self.notes_sent);
                    for p in &mut self.snap.papers {
                        if let Some((id, s)) = sent.remove_entry(&p.id) {
                            p.user_notes = s.text.clone();
                            self.notes_sent.insert(id, s);
                        }
                    }
                    self.hide_removed();
                    if self.snap.feed.query.topic.is_some_and(|id| !self.snap.feeds.iter().any(|f| f.id == id)) {
                        self.show_feed(None, 0);
                    }
                    // A paper read since may match what is being searched for.
                    if self.hits.is_some() {
                        self.send(Cmd::Search(self.search_gen, self.search.text.trim().to_string()));
                    }
                    // Removed on another device.
                    self.picked.retain(|id| self.snap.position(*id).is_some());
                    if self.on_home_base() {
                        self.arrived(&old);
                    }
                    // Forget progress lines for papers no longer in progress.
                    self.progress.retain(|id, _| self.snap.position(*id).is_some_and(|i| self.snap.papers[i].status.busy()));
                    if self.selected.is_none_or(|id| self.paper(id).is_none()) {
                        self.selected = self.visible().first().map(|p| p.id);
                        self.paper_open = false;
                        self.load_notes();
                    }
                    // Changed elsewhere, with nothing typed here meanwhile.
                    let newer = self.notes.text == self.notes_were && self.selected_paper().is_some_and(|p| p.user_notes != self.notes_were);
                    if first_load || self.notes_for != self.selected || newer {
                        self.load_notes();
                    }
                    if !self.search.text.trim().is_empty() {
                        self.search_changed();
                    }
                }
                Ev::NotesSaved(id, text) => {
                    if self.notes_sent.get(&id).is_some_and(|s| s.text == text) {
                        self.notes_sent.remove(&id);
                        if self.notes_for == Some(id) && self.notes.text == text && self.tab == Tab::Notes {
                            self.notify(if self.on_home_base() { "Notes saved locally for sync" } else { "Notes saved" }, false);
                        }
                    }
                }
                Ev::NotesNotSaved(id, text) => {
                    if let Some(s) = self.notes_sent.get_mut(&id).filter(|s| s.text == text) {
                        s.failed = true;
                    }
                }
                Ev::Progress(id, status, msg) => {
                    if status.busy() {
                        self.progress.insert(id, msg);
                    } else {
                        self.ended(id, status, &msg);
                    }
                }
                Ev::Added(results) => {
                    let mut added = 0;
                    for (input, r) in results {
                        match r {
                            Ok((id, true)) => {
                                self.notify(format!("Already in the library: {input}"), false);
                                self.select(id);
                            }
                            Ok((id, false)) => {
                                added += 1;
                                self.filter = Filter::All;
                                self.select(id);
                                self.progress.insert(id, "Queued".into());
                            }
                            Err(e) => self.notify(e, true),
                        }
                    }
                    if added > 0 {
                        self.notify(if added == 1 { format!("Added — {} will read it next", self.reader()) } else { format!("Added {added} papers") }, false);
                    }
                }
                Ev::Home(h) => {
                    if h.error.is_some() {
                        self.feeds_checking = false;
                    }
                    self.home = h;
                }
                Ev::SentHome(n, adding) if n > 0 => {
                    self.sent_at = self.now;
                    self.home.adding = adding;
                    // Where it shows.
                    self.filter = Filter::All;
                    if self.home.error.is_some() {
                        self.notify("Saved here; it goes to the home base once it can be reached", false);
                    } else {
                        self.notify(if n == 1 { "Sending the paper to the home base…".into() } else { format!("Sending {n} papers to the home base…") }, false);
                    }
                }
                Ev::SentHome(..) => {}
                Ev::Synced(r) => self.synced(r),
                Ev::Found(generation, r) => {
                    if generation == self.finding
                        && let Some(f) = &mut self.find
                    {
                        f.found = Some(r);
                    }
                }
                Ev::SearchHits(generation, ids) => {
                    if generation == self.search_gen {
                        self.set_hits(ids);
                    }
                }
                Ev::Answer(generation, r) => {
                    // The list of saved ones has it now.
                    if r.is_ok() {
                        self.send(Cmd::Refresh);
                    }
                    if let Some(chat) = self.chat.as_mut().filter(|c| c.generation == generation) {
                        let r = r.map(|(answer, path)| {
                            chat.path = path.or(chat.path.take());
                            answer
                        });
                        if let Some(t) = chat.turns.last_mut() {
                            t.answer = Some(r);
                        }
                    } else {
                        match r {
                            Ok(_) => self.notify("Your answer is ready, on the Ask page", false),
                            Err(e) => self.notify(format!("Couldn't answer: {e}"), true),
                        }
                    }
                }
                Ev::Error(e) => self.notify(e, true),
                Ev::NotOpened(e) => self.not_opened = Some(e),
                Ev::Info(m) => self.notify(m, false),
                Ev::PagePreview(id, page, px) => {
                    if self.preview_loading.take() == Some((id, page)) && self.paper(id).is_some() {
                        self.page_previews.finish((id, page), px);
                    }
                }
                Ev::LinkPreview(at, linked) => {
                    if self.pdf_link_loading.take() == Some(at) && self.pdf_for == Some(at.0) {
                        self.pdf_links.insert(at, linked);
                    }
                }
                Ev::Contents(id, r) => {
                    // One asked for since, for another paper, is still to come.
                    if self.contents_loading == Some(id) {
                        self.contents_loading = None;
                        self.contents = Some((id, r));
                    }
                }
                Ev::Figures(id, r) => {
                    self.figures_loading.remove(&id);
                    if self.selected == Some(id) {
                        self.figures.insert(id, r);
                    }
                }
                Ev::Refs(id, r) => {
                    self.refs_loading.remove(&id);
                    self.refs.insert(id, r);
                }
                Ev::History(id, v) => {
                    self.history.insert(id, v);
                }
                Ev::Compared(generation, r) => {
                    // The list of saved ones has it now.
                    if r.is_ok() {
                        self.send(Cmd::Refresh);
                    }
                    let shown = self.compare.as_ref().is_some_and(|c| c.generation == generation);
                    if !shown {
                        match &r {
                            Ok(_) => self.notify("Your comparison is ready, on the Compare page", false),
                            Err(e) => self.notify(format!("Comparison failed: {e}"), true),
                        }
                    }
                    if let Some(run) = self.compare.as_mut().filter(|c| c.generation == generation) {
                        if let Err(e) = &r {
                            self.toast = Some((format!("Comparison failed: {e}"), true));
                            self.toast_until = self.now + 8.0;
                        }
                        run.result = Some(r);
                    }
                }
                Ev::FeedsChecked(r) => {
                    self.feeds_checking = false;
                    match r {
                        Ok(0) => self.notify("No new papers in your feeds", false),
                        Ok(n) => self.notify(format!("{n} new paper{} in your feeds", if n == 1 { "" } else { "s" }), false),
                        Err(e) => self.notify(e, true),
                    }
                }
            }
        }
        self.note_hold();
        true
    }

    /// Say once that a usage limit stopped the queue. Trying again doesn't repeat it.
    fn note_hold(&mut self) {
        // Out of reach, the home base's queue isn't known.
        if self.on_home_base() && (self.home.error.is_some() || !self.home.reached) {
            return;
        }
        let q = self.queue();
        if let Some(why) = q.held.as_ref().filter(|_| !self.was_held) {
            self.notify(format!("Reading waits: {why}"), true);
            if let Some(key) = q.waiting.first().and_then(|id| self.paper(*id)).map(|p| p.key.clone()) {
                crate::alerts::post(self, "Reading is waiting", &format!("{why}. It goes on by itself."), &key);
            }
        }
        self.was_held = q.held.is_some();
    }

    fn invalidate_images(&mut self, id: i64) {
        self.figures.remove(&id);
        self.page_previews.retain(|(paper, _), _| *paper != id);
        self.pdf_links.retain(|(paper, ..), _| *paper != id);
    }

    /// A paper's reading ended: say so, here or through the system.
    fn ended(&mut self, id: i64, status: Status, msg: &str) {
        self.progress.remove(&id);
        self.invalidate_images(id);
        let title = self.paper(id).map(|p| p.display_title().to_string()).unwrap_or_default();
        match status {
            Status::Ready => self.notify(format!("Summarized: {title}"), false),
            Status::NeedsPdf => self.notify(format!("No open-access PDF for “{title}”. Drop the PDF on it to finish."), true),
            Status::Failed => self.notify(format!("Failed: {msg}"), true),
            _ => {}
        }
        // Away from the app, the system says so instead.
        let heading = match status {
            Status::Ready => Some("Finished reading"),
            Status::NeedsPdf => Some("Needs its PDF"),
            Status::Failed => Some("Couldn't read it"),
            _ => None,
        };
        if let (Some(heading), Some(key)) = (heading, self.paper(id).map(|p| p.key.clone())) {
            crate::alerts::post(self, heading, &title, &key);
        }
    }

    /// Readings the home base ended since the `old` snapshot. The home base's files may be newer
    /// than what is shown, too.
    fn arrived(&mut self, old: &Snapshot) {
        let ended: Vec<(i64, Status, String)> = self
            .snap
            .papers
            .iter()
            .filter(|p| !p.status.busy())
            .filter(|p| old.position(p.id).is_some_and(|i| {
                let o = &old.papers[i];
                o.status.busy() && (p.status != Status::Ready || old.summary(o) != self.snap.summary(p))
            }))
            .map(|p| (p.id, p.status, p.status_detail.clone().unwrap_or_default()))
            .collect();
        for (id, status, why) in ended {
            self.ended(id, status, &why);
        }
        if self.feeds_checking && !self.snap.feeds.is_empty() && self.snap.feeds.iter().all(|f| f.checked_at.is_some()) {
            self.feeds_checking = false;
        }
    }

    /// A sync with the home base ended.
    fn synced(&mut self, r: papyrus_core::homebase::SyncReport) {
        // Papers sent to be added are told of when they arrive, however long a big PDF took, and
        // opened if the person is still waiting.
        let mut open = self.now - self.sent_at < 20.0;
        for (input, id, here) in &r.added {
            if *here {
                self.notify(format!("Already in the library: {input}"), false);
            } else {
                self.notify(format!("Added — {} on the home base will read it next", self.reader()), false);
            }
            if let Some(id) = id.filter(|_| std::mem::take(&mut open)) {
                self.filter = Filter::All;
                self.select(id);
            }
        }
        if r.joined > 0 {
            self.notify(format!("Added {} of this device's papers to the home base", r.joined), false);
        }
        if r.files > 0 {
            // Figures and PDFs that were missing may be here now.
            self.figures.retain(|_, f| f.as_ref().is_ok_and(|f| !f.is_empty()));
            self.page_previews.retain(|_, p| p.is_some());
            if self.pdf_for.is_some() && self.pdf.page_count() == 0 {
                self.pdf_for = None;
            }
        }
        if r.went_back {
            self.notify("The home base went back to an earlier state (a backup?), so this device's papers were added to it again", false);
        }
        for k in &r.kept_both {
            self.notify(k.clone(), false);
        }
        let trouble = r.rejected.first().or(r.errors.first()).map(|e| match r.rejected.len() + r.errors.len() {
            1 => format!("Home base: {e}"),
            n => format!("Home base: {e} (and {} more)", n - 1),
        });
        // What goes on failing is tried every few seconds, and said once.
        if trouble != self.home_trouble
            && let Some(e) = &trouble
        {
            self.notify(e.clone(), true);
        }
        self.home_trouble = trouble;
    }

    /// Keep the PDF viewer on the selected paper while its tab shows.
    pub fn sync_pdf(&mut self) {
        if self.tab != Tab::Pdf || self.pdf_for == self.selected {
            return;
        }
        self.pdf_for = self.selected;
        self.pdf_touch = Default::default();
        self.pdf_find = None;
        let path = self.selected_paper().and_then(|p| p.pdf.as_ref()).map(|rel| self.root.join(rel));
        if let Some(id) = self.selected.filter(|_| path.is_some() && self.on_home_base()) {
            self.fetch_files(id);
        }
        match path.filter(|p| p.is_file()) {
            Some(p) => {
                if let Err(e) = self.pdf.open_path(&p, None) {
                    self.notify(format!("Couldn't open the PDF: {e}"), true);
                }
            }
            None => self.pdf = PdfView::new(),
        }
    }

    /// Show the PDF's pages dark, or as printed. Only while the app is dark: on a light desk they
    /// are always as printed.
    pub fn toggle_dark_pages(&mut self) {
        self.snap.config.dark_pages = !self.snap.config.dark_pages;
        self.send(Cmd::SaveConfig(self.snap.config.clone()));
    }

    /// Whether tiles came in or went since the last poll. The viewer's own poll doesn't tell of
    /// those it took in between two polls (on a layout, or a change of page theme), and the page
    /// would stay blank until something else redraws the window.
    pub fn pdf_tiles_changed(&mut self) -> bool {
        let tiles = self.pdf.tiles();
        let now = (tiles.len(), tiles.values().filter(|t| t.provisional).count());
        std::mem::replace(&mut self.pdf_tiles, now) != now
    }

    /// The pointer is at `at`, in the PDF viewer's points; or it left.
    pub fn point_at_pdf(&mut self, at: Option<[f32; 2]>) {
        let was = self.pdf_link.take();
        let (Some([x, y]), Some(id), Some(doc)) = (at, self.pdf_for, self.pdf.document().cloned()) else { return };
        let Some((from, _)) = self.pdf.view().hit_page(x, y) else { return };
        let Some(PageLink { rect, target: LinkTarget::Page { page, top }, .. }) = self.pdf.view_mut().link_at(&doc, x, y) else { return };
        let key = (id, from, [rect[0] as i32, rect[1] as i32]);
        let since = was.filter(|l| l.at == key).map_or(self.now, |l| l.since);
        self.pdf_link = Some(PdfLink { at: key, link: Link { from, rect, page, top }, since, view: self.pdf_view() });
    }

    /// Where the PDF stands: a preview goes once this changes.
    fn pdf_view(&self) -> ([f32; 2], f32, [f32; 4]) {
        (self.pdf.scroll(), self.pdf.zoom(), self.pdf.bounds())
    }

    /// Where the link under the pointer is in the window: left, top, width and height.
    pub fn pdf_link_rect(&self, l: &PdfLink) -> [f32; 4] {
        let ([sx, sy], zoom, [left, top, ..]) = l.view;
        let page = self.pdf.view().layout.page_rect(l.link.from);
        let [x0, y0, x1, y1] = l.link.rect;
        [left + page.x0 + x0 * zoom - sx, top + page.y0 + y0 * zoom - sy, (x1 - x0) * zoom, (y1 - y0) * zoom]
    }

    /// Fetch what the link under the pointer leads to once it has rested there; forget the link
    /// once the PDF moves under it. Returns whether to draw again.
    fn keep_pdf_link(&mut self, tx: &mut Tx) -> bool {
        let Some(l) = &self.pdf_link else { return false };
        if self.tab != Tab::Pdf || self.pdf_for != Some(l.at.0) || l.view != self.pdf_view() {
            self.pdf_link = None;
            return true;
        }
        let due = l.since + crate::ui::preview::DELAY;
        if self.now < due {
            tx.wake_at(due);
            return false;
        }
        if self.pdf_link_loading.is_none() && self.pdf_links.get(&l.at).is_none() && let Some(doc) = self.pdf.document().cloned() {
            let (at, link) = (l.at, l.link);
            self.pdf_link_loading = Some(at);
            self.send(Cmd::LinkPreview(at, doc, link));
        }
        true
    }

    /// Keep the pages in step with the setting and the system's appearance.
    pub fn keep_page_theme(&mut self) -> bool {
        let theme = PageTheme::from_dark(self.dark.get() && self.snap.config.dark_pages);
        let changed = self.pdf.page_theme() != theme;
        if changed {
            self.pdf.set_page_theme(theme);
        }
        changed
    }

    /// Have a paper's PDF and figures here, from the home base if need be.
    pub fn fetch_files(&mut self, id: i64) {
        self.files_failed.remove(&id);
        self.send(Cmd::OpenFiles(id));
    }

    /// Hand the PDF to another app, through the system's share sheet.
    pub fn share_pdf(&mut self, id: i64, tx: &mut Tx) {
        let Some(path) = self.paper(id).and_then(|p| p.pdf.as_ref()).map(|rel| self.root.join(rel)) else { return };
        if !path.is_file() {
            self.fetch_files(id);
            self.notify("Getting the PDF from the home base. Share it once it's here.", false);
            return;
        }
        tx.share(rune::Share::new().file(path), "share-pdf", |s: &mut App, r: rune::ShareResult, _: &mut Tx| {
            if let Err(e) = r {
                s.notify(format!("Couldn't share it: {e}"), true);
            }
        });
    }

    pub fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now = now;
        let mut changed = self.drain();
        if self.toast.is_some() {
            if now >= self.toast_until {
                self.toast = None;
                changed = true;
            } else {
                tx.wake_at(self.toast_until);
            }
        }
        // A preview shows once the pointer has rested on a link a moment.
        if let Some((url, _, since)) = &self.link_hover {
            let due = since + crate::ui::preview::DELAY;
            if now < due {
                tx.wake_at(due);
            } else if let (Some(page), Some(id)) = (url.strip_prefix("page:").and_then(|n| n.parse::<usize>().ok()), self.selected) {
                let at = (id, page.saturating_sub(1));
                if self.preview_loading.is_none() && self.page_previews.get(&at).is_none() {
                    self.preview_loading = Some(at);
                    self.send(Cmd::PagePreview(at.0, at.1));
                }
                changed = true;
            } else {
                changed = true;
            }
        }
        changed |= self.keep_pdf_link(tx);
        if let Some(at) = self.undo.as_ref().map(|p| p.at) {
            if now >= at {
                self.commit_removal();
                changed = true;
            } else {
                tx.wake_at(at);
            }
        }
        self.sync_pdf();
        self.sync_refs();
        self.sync_figures();
        // The queue page counts the running reading's time.
        if self.page == Page::Queue && self.queue().running.is_some() {
            tx.wake_at(now + 1.0);
            changed = true;
        }
        changed
    }

    /// Load the selected paper's figures when its Figures tab shows.
    fn sync_figures(&mut self) {
        self.figures.release_oversized(self.selected);
        if self.tab != Tab::Figures || self.page != Page::Library {
            return;
        }
        let Some(id) = self.selected else { return };
        if self.figures.get(&id).is_some() || !self.figures_loading.is_empty() {
            return;
        }
        self.figures_loading.insert(id);
        self.send(Cmd::LoadFigures(id, false));
    }

    /// Find a paper's figures again.
    pub fn refind_figures(&mut self, id: i64) {
        self.figures.remove(&id);
        self.figures_loading.insert(id);
        self.send(Cmd::LoadFigures(id, true));
    }

    /// Load the selected paper's references when its Connections tab shows.
    fn sync_refs(&mut self) {
        if self.tab != Tab::Connections || self.page != Page::Library {
            return;
        }
        let Some(id) = self.selected else { return };
        if self.refs.contains_key(&id) || self.refs_loading.contains(&id) {
            return;
        }
        self.refs_loading.insert(id);
        self.send(Cmd::LoadRefs(id, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, Sender, channel};

    fn paper(id: i64, notes: &str) -> Paper {
        Paper { id, key: format!("p{id}"), title: format!("Paper {id}"), user_notes: notes.into(), starred: id == 2, status: Status::Ready, ..Paper::default() }
    }

    fn snap(papers: Vec<Paper>) -> Snapshot {
        Snapshot { papers, ..Snapshot::default() }
    }

    /// The app with paper 1 selected, and both ends of its worker.
    fn app(papers: Vec<Paper>) -> (App, Sender<Ev>, Receiver<Cmd>) {
        let mut s = App::new("/nowhere".into(), snap(papers));
        let (tx, cmds) = channel();
        let (evs, rx) = channel();
        s.worker = Some(Worker { tx, rx });
        s.load_notes();
        (s, evs, cmds)
    }

    #[test]
    fn filters_keep_late_matches_in_relevance_order() {
        let (mut s, evs, _) = app(vec![paper(1, ""), paper(2, ""), paper(3, "")]);
        evs.send(Ev::SearchHits(s.search_gen, [3, 1, 2].map(|id| papyrus_core::db::Hit { id, in_text: id == 1 }).to_vec())).unwrap();
        s.drain();
        assert_eq!(s.visible().iter().map(|p| p.id).collect::<Vec<_>>(), [3, 1, 2]);
        s.set_filter(Filter::Starred);
        assert_eq!(s.visible().iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_conversation_goes_on_and_is_not_mixed_with_another() {
        let (mut s, evs, cmds) = app(vec![paper(1, "")]);
        let asked = |cmds: &Receiver<Cmd>| cmds.try_iter().filter_map(|c| if let Cmd::Ask(g, q, earlier, to) = c { Some((g, q, earlier.len(), to)) } else { None }).collect::<Vec<_>>();
        let ask = |s: &mut App, q: &str| {
            s.question = TextEdit::new(q);
            s.ask();
        };
        let file = PathBuf::from("answers/one.md");
        ask(&mut s, "One?");
        ask(&mut s, "Too soon?");
        assert_eq!(asked(&cmds), [(1, "One?".into(), 0, None)]);
        assert_eq!(s.question.text, "Too soon?", "what was typed stays");
        evs.send(Ev::Answer(1, Ok(("Yes.".into(), Some(file.clone()))))).unwrap();
        s.drain();
        ask(&mut s, "Why?");
        assert_eq!(asked(&cmds), [(2, "Why?".into(), 1, Some(file.clone()))]);

        // One that failed makes way for the next, and is no part of what was said.
        evs.send(Ev::Answer(2, Err("no plan left".into()))).unwrap();
        s.drain();
        ask(&mut s, "Why, then?");
        assert_eq!(asked(&cmds), [(3, "Why, then?".into(), 1, Some(file))]);
        assert_eq!(s.chat.as_ref().unwrap().turns.len(), 2);

        // Another is begun before the answer comes.
        s.chat = None;
        ask(&mut s, "Two?");
        evs.send(Ev::Answer(3, Ok(("Because.".into(), None)))).unwrap();
        s.drain();
        let chat = s.chat.as_ref().unwrap();
        assert!(chat.waiting() && chat.turns.len() == 1 && chat.path.is_none());
    }

    fn saved(cmds: &Receiver<Cmd>) -> Vec<(i64, String)> {
        cmds.try_iter().filter_map(|c| if let Cmd::SaveNotes(id, text, _) = c { Some((id, text)) } else { None }).collect()
    }

    #[test]
    fn a_title_in_the_add_box_looks_the_paper_up() {
        let mine = Paper { doi: Some("10.48550/arXiv.2312.00752".into()), ..paper(1, "") };
        let (mut s, evs, cmds) = app(vec![mine]);
        let f = |ident: &str| papyrus_core::fetch::Found { ident: ident.into(), title: "T".into(), authors: String::new(), date: String::new(), source: String::new(), abstract_: String::new(), url: String::new(), cited: 0 };
        let look = |s: &mut App, q: &str| {
            s.add = TextEdit::new(q);
            s.submit_add();
            match cmds.try_iter().last() {
                Some(Cmd::Find(generation, asked)) => {
                    assert_eq!(asked, q);
                    generation
                }
                _ => panic!("no search for {q}"),
            }
        };
        let first = look(&mut s, "attention is all");
        let second = look(&mut s, "attention is all you need");
        // The slower answer to the first search doesn't replace the second's.
        evs.send(Ev::Found(second, Ok(vec![f("arXiv:1706.03762"), f("arXiv:2312.00752")]))).unwrap();
        evs.send(Ev::Found(first, Ok(vec![]))).unwrap();
        s.drain();
        let hits = s.find.as_ref().unwrap().found.as_ref().unwrap().as_ref().unwrap().clone();
        assert_eq!(hits.iter().map(|h| s.have(h)).collect::<Vec<_>>(), [None, Some(1)]);

        s.add_found(hits[0].ident.clone());
        assert!(matches!(cmds.try_iter().last(), Some(Cmd::Add(v)) if v == ["arXiv:1706.03762"]));
        assert!(s.find.is_none() && s.add.text.is_empty());

        // A DOI needs no looking up, and an answer after Cancel is dropped.
        s.add = TextEdit::new("10.1186/gb-2014-15-2-r29");
        s.submit_add();
        assert!(matches!(cmds.try_iter().last(), Some(Cmd::Add(_))));
        let late = look(&mut s, "voom");
        s.close_find();
        evs.send(Ev::Found(late, Ok(vec![f("10.1/x")]))).unwrap();
        s.drain();
        assert!(s.find.is_none());
    }

    #[test]
    fn newer_notes_from_another_device_are_shown_and_kept() {
        let (mut s, evs, cmds) = app(vec![paper(1, "old"), paper(2, "")]);
        evs.send(Ev::Snapshot(snap(vec![paper(1, "old, and more from the phone"), paper(2, "")]))).unwrap();
        s.drain();
        assert_eq!(s.notes.text, "old, and more from the phone");
        s.open_paper(2);
        assert!(saved(&cmds).is_empty(), "nothing was typed");

        // Typing is not interrupted; saving says what it was typed over, so the phone's stays.
        s.notes = TextEdit::new("typing");
        evs.send(Ev::Snapshot(snap(vec![paper(1, ""), paper(2, "from the phone")]))).unwrap();
        s.drain();
        assert_eq!(s.notes.text, "typing");
        s.save_notes();
        let sent: Vec<_> = cmds.try_iter().filter_map(|c| if let Cmd::SaveNotes(id, text, base) = c { Some((id, text, base)) } else { None }).collect();
        assert_eq!(sent, [(2, "typing".into(), "".into())]);
    }

    #[test]
    fn a_narrow_window_puts_the_sidebar_away_and_back() {
        let (mut s, _evs, _cmds) = app(vec![]);
        assert!(s.sidebar.is_open());
        s.keep_sidebar(1360.0);
        assert!(s.sidebar.is_open());
        s.keep_sidebar(900.0);
        assert!(!s.sidebar.is_open());
        s.sidebar.toggle();
        s.keep_sidebar(950.0);
        assert!(s.sidebar.is_open(), "opened by hand, it stays");
        s.sidebar.toggle();
        s.keep_sidebar(1300.0);
        assert!(s.sidebar.is_open());

        // Closed before, closed after.
        s.sidebar.toggle();
        s.keep_sidebar(900.0);
        s.keep_sidebar(1300.0);
        assert!(!s.sidebar.is_open());
    }

    #[test]
    fn needs_attention_gathers_what_waits_for_the_person() {
        let with = |id, status| Paper { status, ..paper(id, "") };
        let (mut s, _evs, _cmds) = app(vec![with(1, Status::Ready), with(2, Status::NeedsPdf), with(3, Status::Unread), with(4, Status::Failed), with(5, Status::Queued)]);
        s.set_filter(Filter::Attention);
        let mut ids: Vec<i64> = s.visible().iter().map(|p| p.id).collect();
        ids.sort();
        assert_eq!(ids, [2, 3, 4]);
    }

    #[test]
    fn typed_notes_go_to_their_paper_however_the_app_moves_on() {
        let moves: [(&str, fn(&mut App, &Sender<Ev>)); 5] = [
            ("another filter", |s, _| s.set_filter(Filter::Starred)),
            ("a notification", |s, _| s.open_key("p2")),
            ("a paper just added", |s, evs| {
                evs.send(Ev::Added(vec![("x.pdf".into(), Ok((3, false)))])).unwrap();
                s.drain();
            }),
            ("a paper that was here", |s, evs| {
                evs.send(Ev::Added(vec![("x.pdf".into(), Ok((2, true)))])).unwrap();
                s.drain();
            }),
            ("removing it", |s, _| s.remove_papers(vec![1])),
        ];
        for (what, go) in moves {
            let (mut s, evs, cmds) = app(vec![paper(1, "one"), paper(2, "two")]);
            s.notes = TextEdit::new("one, and more");
            go(&mut s, &evs);
            assert_eq!(saved(&cmds), [(1, "one, and more".into())], "{what}");
            assert_eq!(s.notes_for, s.selected, "{what}");
            assert_eq!(s.notes.text, if s.selected == Some(2) { "two" } else { "" }, "{what}");
        }
    }

    #[test]
    fn a_snapshot_from_before_a_save_does_not_bring_old_notes_back() {
        let (mut s, evs, cmds) = app(vec![paper(1, "old"), paper(2, "")]);
        s.notes = TextEdit::new("new");
        s.open_paper(2);
        s.open_paper(1);
        assert_eq!(s.notes.text, "new");
        evs.send(Ev::Snapshot(snap(vec![paper(1, "old"), paper(2, "")]))).unwrap();
        s.drain();
        assert_eq!(s.notes.text, "new");
        evs.send(Ev::NotesSaved(1, "new".into())).unwrap();
        evs.send(Ev::Snapshot(snap(vec![paper(1, "new, then more elsewhere"), paper(2, "")]))).unwrap();
        s.drain();
        assert_eq!(s.notes.text, "new, then more elsewhere");
        assert_eq!(saved(&cmds), [(1, "new".into())], "saved once");
    }

    #[test]
    fn a_single_paper_update_respects_pending_and_unsubmitted_notes() {
        let (mut s, evs, _cmds) = app(vec![paper(1, "old"), paper(2, "")]);
        let edit = |notes: &str| Ev::Personal(papyrus_core::db::Personal {
            id: 1, starred: true, read_state: ReadState::Read, updated_at: 5, notes: notes.into(),
        });
        s.notes = TextEdit::new("sent");
        s.save_notes();
        evs.send(edit("old")).unwrap();
        s.drain();
        let p = s.paper(1).unwrap();
        assert!(p.starred && p.read_state == ReadState::Read);
        assert_eq!(p.user_notes, "sent");
        evs.send(Ev::NotesSaved(1, "sent".into())).unwrap();
        evs.send(edit("merged")).unwrap();
        s.drain();
        assert_eq!(s.notes.text, "merged");
        s.notes = TextEdit::new("still typing");
        evs.send(edit("later")).unwrap();
        s.drain();
        assert_eq!(s.notes.text, "still typing");
        assert_eq!(s.paper(1).unwrap().user_notes, "later");
    }

    #[test]
    fn only_the_current_edit_gets_a_save_confirmation() {
        let (mut s, evs, _cmds) = app(vec![paper(1, "")]);
        s.tab = Tab::Notes;
        for text in ["one", "two"] {
            s.notes = TextEdit::new(text);
            s.save_notes();
        }
        assert!(s.toast.is_none());
        evs.send(Ev::NotesSaved(1, "one".into())).unwrap();
        s.drain();
        assert!(s.toast.is_none());
        evs.send(Ev::NotesSaved(1, "two".into())).unwrap();
        s.drain();
        assert_eq!(s.toast, Some(("Notes saved".into(), false)));
    }

    #[test]
    fn notes_that_could_not_be_saved_are_kept_and_sent_again() {
        let (mut s, evs, cmds) = app(vec![paper(1, "old"), paper(2, "")]);
        s.notes = TextEdit::new("new");
        s.open_paper(2);
        evs.send(Ev::NotesNotSaved(1, "new".into())).unwrap();
        evs.send(Ev::Snapshot(snap(vec![paper(1, "old"), paper(2, "")]))).unwrap();
        s.drain();
        s.open_paper(1);
        assert_eq!(s.notes.text, "new");
        s.save_notes();
        assert_eq!(saved(&cmds), [(1, "new".into()), (1, "new".into())]);
    }

    #[test]
    fn picking_a_model_changes_the_reader_and_nothing_half_typed() {
        let (mut s, _evs, cmds) = app(vec![paper(1, "")]);
        s.settings_library = TextEdit::new("/half/ty");
        s.settings_home = TextEdit::new("home-ba");
        s.set_reading_to(|r| r.model = "claude-opus-5-5".into());
        let Ok(Cmd::SaveConfig(c)) = cmds.try_recv() else { panic!("not saved") };
        assert_eq!((c.model.as_str(), c.library.as_str(), c.home_base.as_str()), ("claude-opus-5-5", "", ""));

        // With a home base, it is the home base's reader that changes.
        s.snap.config.home_base = "homebase".into();
        (s.home.status.harness, s.home.status.model, s.home.status.effort) = ("claude".into(), "opus".into(), "medium".into());
        s.set_reading_to(|r| r.effort = "high".into());
        let Ok(Cmd::SetReading(r)) = cmds.try_recv() else { panic!("not sent") };
        assert_eq!((r.model.as_str(), r.effort.as_str()), ("opus", "high"));
        assert_eq!(s.reading_now(), r, "it shows at once");
        assert_eq!(s.snap.config.model, "claude-opus-5-5");
        assert!(cmds.try_recv().is_err());

        // So does what reads, with the model it has there; one that isn't there can't be picked.
        let there = |harness: &str, model: &str, installed| papyrus_core::homebase::ReaderThere { harness: harness.into(), model: model.into(), installed };
        s.home.status.readers = vec![there("claude", "opus", true), there("pi", "", false), there("codex", "gpt-test", true)];
        s.pick_harness(papyrus_core::Harness::Pi);
        assert!(cmds.try_recv().is_err());
        s.pick_harness(papyrus_core::Harness::Codex);
        let Ok(Cmd::SetReading(r)) = cmds.try_recv() else { panic!("not sent") };
        assert_eq!((r.harness.as_str(), r.model.as_str(), r.effort.as_str()), ("codex", "gpt-test", "high"));
        assert_eq!((s.reader(), s.snap.config.harness.as_str()), ("Codex", "claude"), "this device's own reader stays");
    }
}
