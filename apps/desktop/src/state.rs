//! The window's state and what the person can do to it.

use crate::worker::{Cmd, Ev, Snapshot, Worker};
use papyrus_core::{Paper, Status};
use reader_rune_view::PdfView;
use rune::{TextEdit, Tx};
use rune_kit::shell::PaneState;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Starred,
    InProgress,
    NeedsPdf,
    Collection(i64),
    Tag(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Library,
    Ask,
    Tags,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Methods,
    Results,
    Pdf,
    Connections,
    Notes,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::Overview, Tab::Methods, Tab::Results, Tab::Pdf, Tab::Connections, Tab::Notes];
    pub const LABELS: [&'static str; 6] = ["Overview", "Methods", "Results", "PDF", "Connections", "Notes"];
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
    pub id: u64,
    pub question: String,
    /// None while the agent is still working.
    pub answer: Option<Result<String, String>>,
}

pub struct App {
    pub root: PathBuf,
    pub snap: Snapshot,
    pub worker: Option<Worker>,
    pub sidebar: PaneState,
    pub page: Page,
    pub filter: Filter,
    pub sort: Sort,
    pub selected: Option<i64>,
    pub tab: Tab,
    pub search: TextEdit,
    pub search_gen: u64,
    /// Full-text hits for the search box, best first (None: no search).
    pub hits: Option<Vec<i64>>,
    pub add: TextEdit,
    pub add_open: bool,
    pub tag_edit: TextEdit,
    pub tag_adding: bool,
    pub collection_edit: TextEdit,
    pub collection_adding: bool,
    pub collection_menu: bool,
    pub notes: TextEdit,
    pub notes_for: Option<i64>,
    pub question: TextEdit,
    pub qa: Vec<Qa>,
    pub qa_gen: u64,
    pub rename_tag: Option<(String, TextEdit)>,
    pub settings_model: TextEdit,
    pub settings_claude: TextEdit,
    pub settings_email: TextEdit,
    pub settings_effort: String,
    pub settings_library: TextEdit,
    pub progress: HashMap<i64, String>,
    pub toast: Option<(String, bool)>,
    pub toast_until: f64,
    pub pdf: PdfView,
    /// Renders LaTeX in Markdown off the UI thread.
    pub math: rune_kit::math::Client,
    pub pdf_for: Option<i64>,
    pub drop_hover: bool,
    pub now: f64,
}

impl App {
    pub fn new(root: PathBuf, snap: Snapshot) -> App {
        let c = snap.config.clone();
        let selected = snap.papers.first().map(|p| p.id);
        App {
            root,
            snap,
            worker: None,
            sidebar: PaneState::new(248.0).range(200.0, 360.0),
            page: Page::Library,
            filter: Filter::All,
            sort: Sort::Added,
            selected,
            tab: Tab::Overview,
            search: TextEdit::new(""),
            search_gen: 0,
            hits: None,
            add: TextEdit::new(""),
            add_open: false,
            tag_edit: TextEdit::new(""),
            tag_adding: false,
            collection_edit: TextEdit::new(""),
            collection_adding: false,
            collection_menu: false,
            notes: TextEdit::new(""),
            notes_for: None,
            question: TextEdit::new(""),
            qa: Vec::new(),
            qa_gen: 0,
            rename_tag: None,
            settings_model: TextEdit::new(c.model),
            settings_claude: TextEdit::new(c.claude_path),
            settings_email: TextEdit::new(c.contact_email),
            settings_effort: if c.effort.is_empty() { "medium".into() } else { c.effort },
            settings_library: TextEdit::new(c.library),
            progress: HashMap::new(),
            toast: None,
            toast_until: 0.0,
            pdf: PdfView::new(),
            math: rune_kit::math::Client::default(),
            pdf_for: None,
            drop_hover: false,
            now: 0.0,
        }
    }

    pub fn send(&self, c: Cmd) {
        if let Some(w) = &self.worker {
            w.send(c);
        }
    }

    pub fn paper(&self, id: i64) -> Option<&Paper> {
        self.snap.papers.iter().find(|p| p.id == id)
    }

    pub fn selected_paper(&self) -> Option<&Paper> {
        self.selected.and_then(|id| self.paper(id))
    }

    pub fn by_key(&self, key: &str) -> Option<&Paper> {
        self.snap.papers.iter().find(|p| p.key == key)
    }

    pub fn notify(&mut self, msg: impl Into<String>, error: bool) {
        self.toast = Some((msg.into(), error));
        self.toast_until = self.now + if error { 8.0 } else { 4.0 };
    }

    /// Papers the list shows: the filter, then the search, then the sort.
    pub fn visible(&self) -> Vec<&Paper> {
        let keep = |p: &&Paper| match &self.filter {
            Filter::All => true,
            Filter::Starred => p.starred,
            Filter::InProgress => p.status.busy() || p.status == Status::Failed,
            Filter::NeedsPdf => p.status == Status::NeedsPdf,
            Filter::Collection(c) => self.snap.collections.iter().find(|x| x.id == *c).is_some_and(|c| p.collections.contains(&c.name)),
            Filter::Tag(t) => p.tags.contains(t),
        };
        if let Some(hits) = &self.hits {
            return hits.iter().filter_map(|id| self.paper(*id)).filter(keep).collect();
        }
        let mut v: Vec<&Paper> = self.snap.papers.iter().filter(keep).collect();
        match self.sort {
            Sort::Added => {}
            Sort::Year => v.sort_by_key(|p| std::cmp::Reverse(p.year.unwrap_or(0))),
            Sort::Title => v.sort_by_key(|p| p.display_title().to_lowercase()),
        }
        v
    }

    pub fn filter_title(&self) -> String {
        match &self.filter {
            Filter::All => "All papers".into(),
            Filter::Starred => "Starred".into(),
            Filter::InProgress => "In progress".into(),
            Filter::NeedsPdf => "Needs PDF".into(),
            Filter::Collection(c) => self.snap.collections.iter().find(|x| x.id == *c).map(|c| c.name.clone()).unwrap_or_default(),
            Filter::Tag(t) => format!("#{t}"),
        }
    }

    pub fn set_filter(&mut self, f: Filter) {
        self.page = Page::Library;
        self.filter = f;
        if let Some(first) = self.visible().first().map(|p| p.id) {
            if !self.visible().iter().any(|p| Some(p.id) == self.selected) {
                self.selected = Some(first);
            }
        }
    }

    pub fn select(&mut self, id: i64) {
        self.page = Page::Library;
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.tag_adding = false;
            self.collection_menu = false;
            self.load_notes();
        }
    }

    pub fn open_key(&mut self, key: &str) {
        if let Some(id) = self.by_key(key).map(|p| p.id) {
            if !self.visible().iter().any(|p| p.id == id) {
                self.filter = Filter::All;
                self.hits = None;
                self.search = TextEdit::new("");
            }
            self.select(id);
            self.tab = Tab::Overview;
        }
    }

    pub fn load_notes(&mut self) {
        let text = self.selected_paper().map(|p| p.user_notes.clone()).unwrap_or_default();
        self.notes = TextEdit::new(text);
        self.notes_for = self.selected;
    }

    pub fn save_notes(&mut self) {
        if let Some(id) = self.notes_for {
            if self.paper(id).is_some_and(|p| p.user_notes != self.notes.text) {
                self.send(Cmd::SaveNotes(id, self.notes.text.clone()));
            }
        }
    }

    pub fn submit_add(&mut self) {
        let text = self.add.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        // Several DOIs or paths at once: one per line (or separated by spaces when none
        // of them is a path with spaces).
        let inputs: Vec<String> = text.lines().flat_map(|l| if l.contains(char::is_whitespace) && !std::path::Path::new(l.trim()).exists() { l.split_whitespace().map(String::from).collect::<Vec<_>>() } else { vec![l.trim().to_string()] }).filter(|s| !s.is_empty()).collect();
        self.send(Cmd::Add(inputs));
        self.add = TextEdit::new("");
        self.add_open = false;
    }

    pub fn add_files(&mut self, paths: &[PathBuf]) {
        let pdfs: Vec<String> = paths.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))).map(|p| p.display().to_string()).collect();
        if pdfs.is_empty() {
            self.notify("Only PDF files can be added", true);
            return;
        }
        self.send(Cmd::Add(pdfs));
    }

    pub fn search_changed(&mut self) {
        let q = self.search.text.trim().to_string();
        self.search_gen += 1;
        if q.is_empty() {
            self.hits = None;
        } else {
            self.send(Cmd::Search(self.search_gen, q));
        }
    }

    pub fn ask(&mut self) {
        let q = self.question.text.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.qa_gen += 1;
        self.qa.push(Qa { id: self.qa_gen, question: q.clone(), answer: None });
        self.send(Cmd::Ask(self.qa_gen, q));
        self.question = TextEdit::new("");
    }

    pub fn save_settings(&mut self) {
        let mut c = self.snap.config.clone();
        c.model = self.settings_model.text.trim().to_string();
        c.claude_path = self.settings_claude.text.trim().to_string();
        c.contact_email = self.settings_email.text.trim().to_string();
        c.effort = self.settings_effort.clone();
        let moved = c.library.trim() != self.settings_library.text.trim();
        c.library = self.settings_library.text.trim().to_string();
        self.snap.config = c.clone();
        self.send(Cmd::SaveConfig(c));
        self.notify(if moved { "Settings saved. Restart Papyrus to open the new library folder." } else { "Settings saved" }, false);
    }

    /// Model or effort picked from a segmented control: saved right away.
    pub fn pick_model(&mut self, m: &str) {
        self.settings_model = TextEdit::new(m);
        self.save_settings();
    }

    pub fn pick_effort(&mut self, e: &str) {
        self.settings_effort = e.to_string();
        self.save_settings();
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
                Ev::Snapshot(s) => {
                    let first_load = self.snap.papers.is_empty();
                    self.snap = s;
                    // Forget progress lines for papers no longer in progress.
                    let busy: Vec<i64> = self.snap.papers.iter().filter(|p| p.status.busy()).map(|p| p.id).collect();
                    self.progress.retain(|id, _| busy.contains(id));
                    if self.selected.is_none_or(|id| self.paper(id).is_none()) {
                        self.selected = self.visible().first().map(|p| p.id);
                        self.load_notes();
                    }
                    if first_load || self.notes_for != self.selected {
                        self.load_notes();
                    }
                    if !self.search.text.trim().is_empty() {
                        self.search_changed();
                    }
                }
                Ev::Progress(id, status, msg) => {
                    if status.busy() {
                        self.progress.insert(id, msg);
                    } else {
                        self.progress.remove(&id);
                        let title = self.paper(id).map(|p| p.display_title().to_string()).unwrap_or_default();
                        match status {
                            Status::Ready => self.notify(format!("Summarized: {title}"), false),
                            Status::NeedsPdf => self.notify(format!("No open-access PDF for “{title}”. Drop the PDF on it to finish."), true),
                            Status::Failed => self.notify(format!("Failed: {msg}"), true),
                            _ => {}
                        }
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
                                self.page = Page::Library;
                                self.selected = Some(id);
                                self.progress.insert(id, "Queued".into());
                            }
                            Err(e) => self.notify(e, true),
                        }
                    }
                    if added > 0 {
                        self.notify(if added == 1 { "Added — Claude will read it next".to_string() } else { format!("Added {added} papers") }, false);
                    }
                }
                Ev::SearchHits(generation, ids) => {
                    if generation == self.search_gen {
                        self.hits = Some(ids);
                    }
                }
                Ev::Answer(id, r) => {
                    if let Some(q) = self.qa.iter_mut().find(|q| q.id == id) {
                        q.answer = Some(r);
                    }
                }
                Ev::Error(e) => self.notify(e, true),
            }
        }
        true
    }

    /// Keep the PDF viewer on the selected paper while its tab shows.
    pub fn sync_pdf(&mut self) {
        if self.tab != Tab::Pdf || self.pdf_for == self.selected {
            return;
        }
        self.pdf_for = self.selected;
        let path = self.selected_paper().and_then(|p| p.pdf.as_ref()).map(|rel| self.root.join(rel));
        match path.filter(|p| p.is_file()) {
            Some(p) => {
                if let Err(e) = self.pdf.open_path(&p, None) {
                    self.notify(format!("Couldn't open the PDF: {e}"), true);
                }
            }
            None => self.pdf = PdfView::new(),
        }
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
        self.sync_pdf();
        changed
    }
}
