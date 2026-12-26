//! The keyboard: every shortcut, the actions they run, and "go to anything" (⌘P).
//!
//! One table, [`SHORTCUTS`], is what the `?` sheet shows and what the palette prints beside its
//! commands, so the keys are learnt by using the palette.

use crate::state::{App, Filter, Page, Tab};
use crate::worker::Cmd;
use papyrus_core::ReadState;
use rune::{Key, KeyEvent, TextEdit, Tx};

/// The command key as the platform writes it.
pub const CMD: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };

/// What a key or a palette row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Paper(i64),
    Filter(Filter),
    Page(Page),
    Tab(Tab),
    Star,
    ReadingMode,
    NextReadState,
    Tag,
    Collection,
    Note,
    OpenPdf,
    DarkPages,
    FindInPdf,
    PdfContents,
    PdfBack,
    PdfForward,
    CopyLink,
    CopyBibtex,
    More,
    ReadAgain,
    ExportPaper,
    Add,
    Search,
    CheckFeeds,
    FeedsSeen,
    Pause(bool),
    Sidebar,
    Help,
    Ask(String),
    Undo,
    Remove,
}

/// The keys, by where they work: (group, [(keys, what)]).
pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Anywhere",
        &[
            ("⌘P", "Go to anything: papers, pages and commands"),
            ("?", "Show these keys"),
            ("Tab / ⇧Tab", "Move between controls; arrows move within groups"),
            ("Return", "Activate the focused control"),
            ("⌘K", "Ask the library"),
            ("⌘N or a", "Add a paper"),
            ("/ or ⌘F", "Search the library"),
            ("⌘,", "Settings"),
            ("⌘⇧B", "Show or hide the sidebar"),
            ("Esc", "Back out one step: a menu, a field, focus mode, a page"),
            ("⌘Z", "Undo a removal (for a few seconds)"),
        ],
    ),
    (
        "Go to: g, then",
        &[
            ("g a", "All papers"),
            ("g s", "Starred"),
            ("g n", "Following"),
            ("g q", "Reading queue"),
            ("g w", "Needs attention"),
            ("g u", "Not read yet"),
            ("g p", "Needs PDF"),
            ("g t", "To read"),
            ("g r", "Reading"),
            ("g d", "Read (done)"),
            ("g k", "Ask the library"),
            ("g c", "Compare"),
            ("g ,", "Settings"),
            ("g g", "First paper in the list"),
        ],
    ),
    (
        "The paper",
        &[
            ("j k or ↓ ↑", "Next or previous paper"),
            ("G", "Last paper in the list"),
            ("Enter or f", "Focus mode: the paper alone in the window"),
            ("[ ]", "Previous or next tab"),
            ("1 – 7", "Overview, Methods, Results, Figures, PDF, Related, Notes"),
            ("Space ⇧Space", "Scroll the paper down or up a page"),
            ("s", "Star or unstar"),
            ("r", "Mark it: to read, reading, read, unmarked"),
            ("t", "Add a tag"),
            ("c", "Add to a collection"),
            ("n", "Write a note"),
            ("o", "Open the PDF in another app"),
            ("d", "Dark or original PDF pages (PDF tab, while the app is dark)"),
            ("z", "Enlarge the figures; ← → step, ⌘+ ⌘− zoom (Figures tab)"),
            ("y", "Copy the note link [[key]]"),
            ("⇧Y", "Copy BibTeX"),
            (".", "More actions"),
            ("⌘⌫", "Remove from the library, or the selected papers (you can undo it)"),
            ("h", "Highlight the selected PDF text (PDF tab)"),
            ("⌘F", "Find in the PDF (PDF tab)"),
            ("i", "The PDF's sections and tables (PDF tab)"),
            ("⌘G ⌘⇧G", "Next or previous place it was found"),
            ("⌘[ or ⌘]", "Back to where you were in the PDF, or forward (PDF tab)"),
        ],
    ),
    (
        "Following",
        &[("j k or ↓ ↑", "Next or previous paper"), ("a or Enter", "Add it to the library"), ("x", "Dismiss it"), ("o", "Open it in the browser")],
    ),
    ("Reading queue", &[("p", "Pause or resume")]),
];

/// The key a shortcut table entry gives for an action, to print beside it.
fn keys_for(act: &Act) -> &'static str {
    match act {
        Act::Filter(Filter::All) => "g a",
        Act::Filter(Filter::Starred) => "g s",
        Act::Filter(Filter::Attention) => "g w",
        Act::Filter(Filter::Unread) => "g u",
        Act::Filter(Filter::NeedsPdf) => "g p",
        Act::Filter(Filter::Reading(ReadState::ToRead)) => "g t",
        Act::Filter(Filter::Reading(ReadState::Reading)) => "g r",
        Act::Filter(Filter::Reading(ReadState::Read)) => "g d",
        Act::Page(Page::Feed) => "g n",
        Act::Page(Page::Queue) => "g q",
        Act::Page(Page::Ask) => "⌘K",
        Act::Page(Page::Compare) => "g c",
        Act::Page(Page::Settings) => "⌘,",
        Act::Tab(t) => ["1", "2", "3", "4", "5", "6", "7"][Tab::ALL.iter().position(|x| x == t).unwrap_or(0)],
        Act::Star => "s",
        Act::ReadingMode => "Enter",
        Act::NextReadState => "r",
        Act::Tag => "t",
        Act::Collection => "c",
        Act::Note => "n",
        Act::OpenPdf => "o",
        Act::DarkPages => "d",
        Act::FindInPdf => "⌘F",
        Act::PdfContents => "i",
        Act::PdfBack => "⌘[",
        Act::PdfForward => "⌘]",
        Act::CopyLink => "y",
        Act::CopyBibtex => "⇧Y",
        Act::More => ".",
        Act::Remove => "⌘⌫",
        Act::Add => "a",
        Act::Search => "/",
        Act::Pause(_) => "p",
        Act::Sidebar => "⌘⇧B",
        Act::Help => "?",
        _ => "",
    }
}

/// A key as the platform writes it: ⌘ stays ⌘ on a Mac and reads Ctrl+ elsewhere.
pub fn shown(keys: &str) -> String {
    keys.replace('⌘', CMD)
}

/// One row of the palette.
#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    /// Grey text after the title: a paper's authors and year, a command's group.
    pub detail: String,
    pub keys: String,
    pub act: Act,
}

fn item(title: impl Into<String>, detail: &str, act: Act) -> Item {
    Item { title: title.into(), detail: detail.into(), keys: shown(keys_for(&act)), act }
}

/// Every command the state allows. Only build tags and collections for a query.
fn commands(s: &App, searching: bool) -> Vec<Item> {
    let mut v = Vec::new();
    if let Some(p) = &s.undo {
        v.push(Item { title: format!("Undo: {}", p.label), detail: "Undo".into(), keys: shown("⌘Z"), act: Act::Undo });
    }
    v.extend([
        item("All papers", "Go to", Act::Filter(Filter::All)),
        item("Starred", "Go to", Act::Filter(Filter::Starred)),
        item("Following", "Go to", Act::Page(Page::Feed)),
        item("Reading queue", "Go to", Act::Page(Page::Queue)),
        item("Needs attention", "Go to", Act::Filter(Filter::Attention)),
        item("Not read yet", "Go to", Act::Filter(Filter::Unread)),
        item("Needs PDF", "Go to", Act::Filter(Filter::NeedsPdf)),
        item("To read", "Go to", Act::Filter(Filter::Reading(ReadState::ToRead))),
        item("Reading", "Go to", Act::Filter(Filter::Reading(ReadState::Reading))),
        item("Read", "Go to", Act::Filter(Filter::Reading(ReadState::Read))),
        item("Ask the library", "Go to", Act::Page(Page::Ask)),
        item("Compare papers", "Go to", Act::Page(Page::Compare)),
        item("Manage tags", "Go to", Act::Page(Page::Tags)),
        item("Settings", "Go to", Act::Page(Page::Settings)),
    ]);
    if let Some(p) = s.selected_paper() {
        let here = "This paper";
        v.push(item(if p.starred { "Unstar" } else { "Star" }, here, Act::Star));
        v.push(item(if s.reading { "Leave focus mode" } else { "Focus mode" }, here, Act::ReadingMode));
        let next = next_read_state(p.read_state);
        v.push(item(if next == ReadState::None { "Clear its reading mark".to_string() } else { format!("Mark as {}", next.label().to_lowercase()) }, here, Act::NextReadState));
        v.push(item("Add a tag", here, Act::Tag));
        v.push(item("Add to a collection", here, Act::Collection));
        v.push(item("Write a note", here, Act::Note));
        if p.pdf.is_some() {
            v.push(item("Open the PDF in another app", here, Act::OpenPdf));
            if s.dark.get() {
                v.push(item(if s.snap.config.dark_pages { "Original PDF pages" } else { "Dark PDF pages" }, "PDF", Act::DarkPages));
            }
        }
        if s.pdf_shows() {
            v.push(item("Find in the PDF", "PDF", Act::FindInPdf));
            v.push(item(if s.contents_open { "Hide the PDF's contents" } else { "Contents and tables of the PDF" }, "PDF", Act::PdfContents));
            if s.pdf.can_back() {
                v.push(item("Back to where you were in the PDF", "PDF", Act::PdfBack));
            }
            if s.pdf.can_forward() {
                v.push(item("Forward in the PDF", "PDF", Act::PdfForward));
            }
        }
        v.push(item("Copy the note link", here, Act::CopyLink));
        v.push(item("Copy BibTeX", here, Act::CopyBibtex));
        if !p.status.busy() {
            v.push(item(if s.snap.summary(p).is_some() { "Read it again…" } else { "Try again" }, here, Act::ReadAgain));
        }
        v.push(item("Export this paper…", here, Act::ExportPaper));
        v.push(item("More actions…", here, Act::More));
        v.push(item("Remove from library", here, Act::Remove));
        for (t, label) in Tab::ALL.iter().zip(Tab::LABELS) {
            v.push(item(format!("Show {label}"), "Tab", Act::Tab(*t)));
        }
    }
    v.push(item("Add a paper", "Library", Act::Add));
    v.push(item("Search the library", "Library", Act::Search));
    if !s.snap.feeds.is_empty() {
        v.push(item("Check for new papers now", "Following", Act::CheckFeeds));
        if s.unseen_feed_items() > 0 {
            v.push(item("Mark all new papers seen", "Following", Act::FeedsSeen));
        }
    }
    let paused = s.queue().paused;
    v.push(item(if paused { "Resume reading" } else { "Pause reading" }, "Reading queue", Act::Pause(!paused)));
    v.push(item("Show or hide the sidebar", "Window", Act::Sidebar));
    v.push(item("Keyboard shortcuts", "Help", Act::Help));
    if !searching {
        return v;
    }
    for c in &s.snap.collections {
        v.push(item(c.name.clone(), "Collection", Act::Filter(Filter::Collection(c.id))));
    }
    for t in &s.snap.tags {
        v.push(item(format!("#{}", t.tag), "Tag", Act::Filter(Filter::Tag(t.tag.clone()))));
    }
    v
}

pub fn paper_item(p: &papyrus_core::Paper) -> Item {
    let who = p.authors.first().map(|a| a.rsplit(' ').next().unwrap_or(a).to_string()).unwrap_or_default();
    let detail = match (who.is_empty(), p.year) {
        (false, Some(y)) => format!("{who}{}, {y}", if p.authors.len() > 1 { " et al." } else { "" }),
        (false, None) => who,
        (true, Some(y)) => y.to_string(),
        (true, None) => String::new(),
    };
    item(p.display_title(), &detail, Act::Paper(p.id))
}

/// A single normalized string per paper, built on the first typed palette query.
pub struct PaperSearch {
    text: String,
    title_end: usize,
}

impl PaperSearch {
    fn new(p: &papyrus_core::Paper) -> Self {
        let title = p.display_title().to_lowercase();
        let year = p.year.map(|y| y.to_string()).unwrap_or_default();
        let rest = format!("{} {} {} {} {}", paper_item(p).detail, p.authors.join(" "), p.key, year, p.tags.join(" "));
        Self { title_end: title.len(), text: format!("{title} {}", rest.to_lowercase()) }
    }

    fn rank(&self, query: &str) -> Option<i32> {
        score_folded(&self.text[..self.title_end], query).max(score_folded(&self.text, query).map(|n| n - 50))
    }
}

/// How well `query` finds `hay`: every word must be in it, whole or as letters in order.
/// Higher is better; whole words at a word's start count most.
fn score(hay: &str, query: &str) -> Option<i32> {
    score_folded(&hay.to_lowercase(), &query.to_lowercase())
}

fn score_folded(hay: &str, query: &str) -> Option<i32> {
    let mut total = 0;
    for word in query.split_whitespace() {
        if let Some(at) = hay.find(word) {
            let starts_word = at == 0 || !hay[..at].chars().next_back().is_some_and(char::is_alphanumeric);
            total += 100 + if starts_word { 60 } else { 0 } + if at == 0 { 40 } else { 0 } - (at as i32 / 8).min(30);
        } else {
            let mut chars = hay.chars();
            if !word.chars().all(|w| chars.any(|h| h == w)) {
                return None;
            }
            total += 10;
        }
    }
    Some(total)
}

/// Only commands and ranked matches need full items. With no query the paper tail
/// is just IDs, in list order. Build the actual items as the user scrolls.
pub struct Palette {
    pub items: Vec<Item>,
    pub papers: Vec<i64>,
}

impl Palette {
    pub fn action(&self, at: usize) -> Option<Act> {
        if at < self.items.len() {
            Some(self.items[at].act.clone())
        } else {
            self.papers.get(at - self.items.len()).copied().map(Act::Paper)
        }
    }
}

pub fn palette_items(s: &App, query: &str) -> Palette {
    let q = query.trim();
    let items = commands(s, !q.is_empty());
    if q.is_empty() {
        let papers = s.visible().iter().map(|p| p.id).collect();
        return Palette { items, papers };
    }
    const LIMIT: usize = 60;
    let query = q.to_lowercase();
    let mut scored: Vec<_> = items.into_iter().filter_map(|item| {
        let title = score(&item.title, q);
        let rest = score(&format!("{} {}", item.title, item.detail), q).map(|n| n - 50);
        title.max(rest).map(|n| (n, item))
    }).collect();
    let index = s.snap.indexes.palette.get_or_init(|| s.snap.papers.iter().map(PaperSearch::new).collect());
    // Rank indices before allocating display strings. Library order breaks ties.
    let mut matches: Vec<_> = index.iter().enumerate()
        .filter_map(|(i, entry)| entry.rank(&query).map(|n| (std::cmp::Reverse(n), i)))
        .collect();
    if matches.len() > LIMIT {
        matches.select_nth_unstable(LIMIT);
        matches.truncate(LIMIT);
    }
    matches.sort_unstable();
    scored.extend(matches.into_iter().map(|(std::cmp::Reverse(n), i)| (n, paper_item(&s.snap.papers[i]))));
    scored.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let mut v: Vec<Item> = scored.into_iter().map(|(_, i)| i).take(LIMIT).collect();
    v.push(Item { title: format!("Ask the library: “{q}”"), detail: format!("{} answers from your papers", s.reader()), keys: String::new(), act: Act::Ask(q.to_string()) });
    Palette { items: v, papers: Vec::new() }
}

fn next_read_state(r: ReadState) -> ReadState {
    match r {
        ReadState::None => ReadState::ToRead,
        ReadState::ToRead => ReadState::Reading,
        ReadState::Reading => ReadState::Read,
        ReadState::Read => ReadState::None,
    }
}

/// Open the palette, empty.
pub fn open_palette(s: &mut App, tx: &mut Tx) {
    s.help_open = false;
    s.palette_open = true;
    s.palette_query = TextEdit::new("");
    s.palette_at = 0;
    tx.focus("palette-input", false);
}

/// Run an action.
pub fn run(s: &mut App, act: Act, tx: &mut Tx) {
    let id = s.selected;
    match act {
        Act::Paper(pid) => {
            s.save_notes();
            if !s.visible().iter().any(|p| p.id == pid) {
                s.set_filter(Filter::All);
            }
            s.open_paper(pid);
            tx.scroll_into_view_in("paper-list", format!("paper-{pid}"));
        }
        Act::Filter(f) => s.set_filter(f),
        Act::Page(Page::Ask) => {
            s.page = Page::Ask;
            tx.focus("ask-input", true);
        }
        Act::Page(p) => s.go(p),
        Act::Tab(t) => s.show_tab(t),
        Act::Star => {
            if let Some(p) = s.selected_paper() {
                let (pid, on) = (p.id, !p.starred);
                s.send(Cmd::Star(pid, on));
            }
        }
        Act::ReadingMode => {
            let on = !s.reading;
            s.set_reading(on);
        }
        Act::NextReadState => {
            if let Some(p) = s.selected_paper() {
                let (pid, next) = (p.id, next_read_state(p.read_state));
                s.send(Cmd::SetReadState(pid, next));
                s.notify(if next == ReadState::None { "Reading mark cleared".to_string() } else { format!("Marked {}", next.label().to_lowercase()) }, false);
            }
        }
        Act::Tag if id.is_some() => {
            s.page = Page::Library;
            s.paper_open = true;
            s.leave_pdf();
            s.tags_editing = true;
            s.tag_adding = true;
            s.tag_edit = TextEdit::new("");
            tx.focus("tag-input", true);
        }
        Act::Collection if id.is_some() => {
            s.page = Page::Library;
            s.paper_open = true;
            s.leave_pdf();
            s.tags_editing = true;
            s.collection_menu = true;
            s.collection_edit = TextEdit::new("");
            tx.focus("collection-input", true);
        }
        Act::Note if id.is_some() => {
            s.show_tab(Tab::Notes);
            tx.focus("notes-editor", true);
        }
        Act::DarkPages => s.toggle_dark_pages(),
        Act::FindInPdf => s.open_pdf_find(tx),
        Act::PdfContents => s.contents_open = !s.contents_open,
        Act::PdfBack => _ = s.pdf.back(),
        Act::PdfForward => _ = s.pdf.forward(),
        Act::OpenPdf => {
            if let Some(path) = s.selected_paper().and_then(|p| p.pdf.as_ref()).map(|rel| s.root.join(rel)) {
                let _ = tx.open_path(&path);
            }
        }
        Act::CopyLink => {
            if let Some(key) = s.selected_paper().map(|p| p.key.clone()) {
                tx.copy(format!("[[{key}]]"));
                s.notify(format!("Copied [[{key}]]"), false);
            }
        }
        Act::CopyBibtex => {
            if let Some(bib) = s.selected_paper().map(|p| p.bibtex()) {
                tx.copy(bib);
                s.notify("Copied BibTeX", false);
            }
        }
        Act::More if id.is_some() => {
            s.page = Page::Library;
            s.paper_open = true;
            s.more_open = true;
        }
        Act::ReadAgain => {
            if let Some(p) = s.selected_paper() {
                if s.snap.summary(p).is_some() {
                    s.page = Page::Library;
                    s.paper_open = true;
                    s.open_reread();
                } else {
                    let pid = p.id;
                    s.send(Cmd::Retry(pid));
                }
            }
        }
        Act::ExportPaper => {
            if let Some((pid, key)) = s.selected_paper().map(|p| (p.id, p.key.clone())) {
                s.export(Some(vec![pid]), &key, tx);
            }
        }
        Act::Add => {
            s.go(Page::Library);
            s.reading = false;
            s.add_open = true;
            tx.focus("add-input", true);
        }
        Act::Search => {
            s.go(Page::Library);
            s.reading = false;
            tx.focus("search-input", true);
        }
        Act::CheckFeeds => {
            s.page = Page::Feed;
            s.feeds_checking = true;
            s.send(Cmd::CheckFeeds(None));
        }
        Act::FeedsSeen => s.send(Cmd::MarkFeedsSeen),
        Act::Pause(on) => {
            s.send(Cmd::Pause(on));
            s.notify(if on { "Reading paused: the paper being read finishes" } else { "Reading resumed" }, false);
        }
        Act::Sidebar => s.sidebar.toggle(),
        Act::Help => {
            s.palette_open = false;
            s.help_open = true;
        }
        Act::Ask(q) => {
            s.page = Page::Ask;
            s.chat = None;
            s.question = TextEdit::new(q);
            s.ask();
            tx.focus("ask-input", false);
        }
        Act::Undo => s.undo_removal(),
        Act::Remove => {
            if s.selecting {
                s.remove_picked();
            } else {
                s.remove_papers(s.selected.into_iter().collect());
            }
        }
        Act::Tag | Act::Collection | Act::Note | Act::More => {}
    }
}

/// `g`, then a letter.
fn go(s: &mut App, key: &str, tx: &mut Tx) -> bool {
    let act = match key {
        "a" => Act::Filter(Filter::All),
        "s" => Act::Filter(Filter::Starred),
        "n" => Act::Page(Page::Feed),
        "q" => Act::Page(Page::Queue),
        "w" => Act::Filter(Filter::Attention),
        "u" => Act::Filter(Filter::Unread),
        "p" => Act::Filter(Filter::NeedsPdf),
        "t" => Act::Filter(Filter::Reading(ReadState::ToRead)),
        "r" => Act::Filter(Filter::Reading(ReadState::Reading)),
        "d" => Act::Filter(Filter::Reading(ReadState::Read)),
        "k" => Act::Page(Page::Ask),
        "c" => Act::Page(Page::Compare),
        "," => Act::Page(Page::Settings),
        "g" => {
            s.page = Page::Library;
            if let Some(first) = s.visible().first().map(|p| p.id) {
                run(s, Act::Paper(first), tx);
            }
            return true;
        }
        _ => return false,
    };
    s.reading = false;
    run(s, act, tx);
    true
}

/// Every key the window gets that no focused control took.
pub fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if rune_kit::shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    if ev.is_command('p') {
        if s.palette_open {
            s.palette_open = false;
        } else {
            open_palette(s, tx);
        }
        return true;
    }
    // Never dispatch actions to the library behind a modal sheet.
    if s.palette_open || s.help_open {
        return false;
    }
    if ev.is_command('z') && !ev.mods.shift && s.undo.is_some() && !tx.text_focused() {
        s.undo_removal();
        return true;
    }
    if ev.key == Key::Backspace && ev.mods.cmd && s.page == Page::Library && !tx.text_focused() {
        run(s, Act::Remove, tx);
        return true;
    }
    if ev.is_command('n') || ev.is_command('l') {
        run(s, Act::Add, tx);
        return true;
    }
    if ev.is_command('f') {
        run(s, if s.pdf_shows() { Act::FindInPdf } else { Act::Search }, tx);
        return true;
    }
    if s.pdf_shows() {
        if ev.is_command('g') && !s.pdf.search_query().is_empty() {
            s.step_pdf_find(!ev.mods.shift);
            return true;
        }
        if ev.is_command('[') || ev.is_command(']') {
            run(s, if ev.is_command('[') { Act::PdfBack } else { Act::PdfForward }, tx);
            return true;
        }
    }
    if ev.is_command('k') {
        s.reading = false;
        run(s, Act::Page(Page::Ask), tx);
        return true;
    }
    if ev.is_command(',') {
        s.reading = false;
        s.page = Page::Settings;
        return true;
    }
    if tx.text_focused() {
        // Esc leaves a field, so the keys work again.
        if ev.key == Key::Escape {
            tx.blur();
            return true;
        }
        return false;
    }
    let text = if let Key::Text(t) = &ev.key { t.as_str() } else { "" };
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl;
    if s.g_pending {
        s.g_pending = false;
        if plain && go(s, text, tx) {
            return true;
        }
        // Any other key just ends the wait.
        return ev.key == Key::Escape || !text.is_empty();
    }
    if plain {
        match text {
            "?" => {
                s.help_open = true;
                return true;
            }
            "g" => {
                s.g_pending = true;
                return true;
            }
            _ => {}
        }
        let handled = match s.page {
            Page::Library => library_key(s, ev, text, tx),
            Page::Feed => feed_key(s, ev, text, tx),
            Page::Queue if text == "p" => {
                let on = !s.queue().paused;
                run(s, Act::Pause(on), tx);
                true
            }
            _ => false,
        };
        if handled {
            return true;
        }
    }
    if ev.key == Key::Escape {
        return back(s, tx);
    }
    false
}

/// Esc: close or leave the innermost thing.
fn back(s: &mut App, tx: &mut Tx) -> bool {
    if s.sections_open {
        s.sections_open = false;
    } else if s.more_open {
        s.more_open = false;
    } else if s.selecting {
        s.set_selecting(false);
    } else if s.highlight_draft.is_some() {
        s.highlight_draft = None;
    } else if s.pdf_find.is_some() && s.pdf_shows() {
        s.close_pdf_find(tx);
    } else if s.contents_open && s.pdf_shows() {
        s.contents_open = false;
    } else if s.tags_editing || s.collection_menu {
        s.tags_editing = false;
        s.tag_adding = false;
        s.collection_menu = false;
    } else if s.reading {
        s.set_reading(false);
    } else if s.paper_alone() {
        s.back_from_paper(tx);
    } else if s.find.is_some() {
        s.close_find();
    } else if !s.search.text.is_empty() {
        crate::ui::list::clear_search(s);
    } else if s.page == Page::Feed && s.feed_at.is_some() {
        s.feed_at = None;
    } else if s.page != Page::Library {
        s.page = Page::Library;
    } else {
        return false;
    }
    true
}

fn library_key(s: &mut App, ev: &KeyEvent, text: &str, tx: &mut Tx) -> bool {
    let ids: Vec<i64> = s.visible().iter().map(|p| p.id).collect();
    let at = s.selected.and_then(|id| ids.iter().position(|x| *x == id));
    let mut to = |s: &mut App, i: usize| {
        if let Some(&id) = ids.get(i) {
            run(s, Act::Paper(id), tx);
        }
    };
    let last = ids.len().saturating_sub(1);
    let pdf = s.tab == Tab::Pdf;
    match (&ev.key, text) {
        (Key::Down, _) | (_, "j") => to(s, at.map_or(0, |i| (i + 1).min(last))),
        (Key::Up, _) | (_, "k") => to(s, at.map_or(0, |i| i.saturating_sub(1))),
        (Key::End, _) | (_, "G") => to(s, last),
        (Key::Home, _) => to(s, 0),
        (Key::Enter, _) if s.selected.is_some() && !s.reading => s.set_reading(true),
        (_, "f") if s.selected.is_some() => run(s, Act::ReadingMode, tx),
        (_, "[") | (_, "]") => {
            let i = Tab::ALL.iter().position(|t| *t == s.tab).unwrap_or(0);
            let n = Tab::ALL.len();
            s.show_tab(Tab::ALL[if text == "]" { (i + 1) % n } else { (i + n - 1) % n }]);
        }
        (_, d @ ("1" | "2" | "3" | "4" | "5" | "6" | "7")) => s.show_tab(Tab::ALL[d.parse::<usize>().unwrap_or(1) - 1]),
        (_, " ") if !pdf => tx.scroll_page("detail-scroll", if ev.mods.shift { -1 } else { 1 }),
        (_, "h") if pdf => {
            if s.capture_highlight() {
                tx.focus("highlight-note", false);
            }
        }
        (_, "i") if s.pdf_shows() => run(s, Act::PdfContents, tx),
        (_, "d") if pdf && s.dark.get() => run(s, Act::DarkPages, tx),
        (_, "s") if !pdf => run(s, Act::Star, tx),
        (_, "r") => run(s, Act::NextReadState, tx),
        (_, "t") => run(s, Act::Tag, tx),
        (_, "c") => run(s, Act::Collection, tx),
        (_, "n") => run(s, Act::Note, tx),
        (_, "o") => run(s, Act::OpenPdf, tx),
        (_, "z") if s.tab == Tab::Figures && s.selected.and_then(|id| s.figures.get(&id)).is_some_and(|r| r.as_ref().is_ok_and(|v| !v.is_empty())) => s.open_figure(0),
        (_, "y") => run(s, Act::CopyLink, tx),
        (_, "Y") => run(s, Act::CopyBibtex, tx),
        (_, ".") => run(s, Act::More, tx),
        (_, "a") => run(s, Act::Add, tx),
        (_, "/") => run(s, Act::Search, tx),
        _ => return false,
    }
    true
}

fn feed_key(s: &mut App, ev: &KeyEvent, text: &str, tx: &mut Tx) -> bool {
    let ids: Vec<i64> = s.feed_visible().iter().map(|i| i.id).collect();
    if ids.is_empty() {
        return false;
    }
    let at = s.feed_at.and_then(|id| ids.iter().position(|x| *x == id));
    let mut to = |s: &mut App, i: usize| {
        let id = ids[i.min(ids.len() - 1)];
        s.feed_at = Some(id);
        tx.scroll_into_view_in("page-scroll", format!("item-{id}"));
    };
    match (&ev.key, text) {
        (Key::Down, _) | (_, "j") => to(s, at.map_or(0, |i| i + 1)),
        (Key::Up, _) | (_, "k") => to(s, at.map_or(0, |i| i.saturating_sub(1))),
        (Key::End, _) | (_, "G") => to(s, ids.len() - 1),
        (Key::Home, _) => to(s, 0),
        (Key::Enter, _) | (_, "a") | (_, "x") | (_, "o") => {
            let Some(i) = at else { return false };
            let it = s.feed_visible()[i].clone();
            match text {
                "o" => {
                    let _ = tx.open_url(&it.url);
                    return true;
                }
                "x" => s.remove(crate::undo::Undoable::FeedItem(it.id), format!("Dismissed “{}”", crate::ui::detail::short(&it.title))),
                _ => {
                    s.send(Cmd::AddFromFeed(it.id, it.ident.clone()));
                    s.notify(format!("Adding “{}”", it.title), false);
                }
            }
            // On to the next one, which takes this one's place.
            s.feed_at = ids.get(i + 1).or(i.checked_sub(1).and_then(|j| ids.get(j))).copied();
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_keeps_the_best_matches_and_their_library_order() {
        let papers = (1..=100).map(|id| papyrus_core::Paper {
            id, title: if id == 100 { "Δelta gEnOmEs" } else { "Some other group of genomes" }.into(),
            key: format!("study{id}"), ..Default::default()
        }).collect();
        let s = App::new("/nowhere".into(), crate::snapshot::Snapshot { papers, ..Default::default() });
        let result = palette_items(&s, "GENOMES");
        assert_eq!(result.items.len(), 61);
        assert_eq!(result.action(0), Some(Act::Paper(100)));
        assert_eq!(result.action(1), Some(Act::Paper(1)));
        assert_eq!(palette_items(&s, "δELTA").action(0), Some(Act::Paper(100)));
        assert_eq!(palette_items(&s, "study99").action(0), Some(Act::Paper(99)));
    }

    #[test]
    fn scores_prefer_whole_words_at_the_start() {
        assert!(score("Moderated estimation of fold change", "fold").unwrap() > score("Moderated estimation of fold change", "old").unwrap());
        assert!(score("Attention is all you need", "att").unwrap() > score("Moderated estimation", "est").unwrap());
        assert!(score("Reading queue", "rq").is_some());
        assert!(score("Reading queue", "qr").is_none());
        assert!(score("DESeq2 love2014moderated", "love 2014").is_some());
        assert!(score("Settings", "xyz").is_none());
    }

    #[test]
    fn every_action_key_is_in_the_sheet() {
        let sheet: Vec<&str> = SHORTCUTS.iter().flat_map(|(_, keys)| keys.iter().map(|(k, _)| *k)).collect();
        for act in [Act::Star, Act::NextReadState, Act::Tag, Act::Collection, Act::Note, Act::OpenPdf, Act::DarkPages, Act::FindInPdf, Act::PdfContents, Act::PdfBack, Act::PdfForward, Act::CopyLink, Act::CopyBibtex, Act::More, Act::Help, Act::Filter(Filter::Starred), Act::Page(Page::Feed)] {
            let k = keys_for(&act);
            assert!(sheet.iter().any(|s| s.split(" or ").any(|part| part == k) || *s == k), "{k} for {act:?} is not in the sheet");
        }
    }
}
