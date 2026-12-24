//! Papyrus in the hand. An iPhone, and an iPad held upright, show one screen at a time, each a
//! step deeper: the list of papers, a page, a paper. The menu is a sheet over the list. An iPad on its side has room for the
//! desktop's three panes.
//!
//! What is open is kept in plain fields ([`App::screens`] reads them), which any handler may
//! change; [`App::keep_screens`] moves the sliding stack to match. The screens are drawn in
//! `ui::phone`.

use crate::state::{App, Filter, Page};
use crate::worker::Cmd;
use rune::Tx;
use rune_kit::shell::NavigationPhase;
use rune_kit::{NavigationStack, NavigationStackState, SheetConfig, SheetDesktopPresentation, SheetDetent, SheetState};
use std::path::PathBuf;

/// Whether this is a device no reader (Claude Code, pi) runs on: papers are read on a home base
/// only, and files live in the app's own folder.
pub const MOBILE: bool = cfg!(target_os = "ios");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// The list of papers, under everything else.
    List,
    /// Ask, Following, Settings and the like.
    Page(Page),
    Paper,
}

/// Whether a window this size gets one screen at a time. The desktop's never is so small, but
/// its narrowest leaves a paper little room, which a tablet can do better than.
pub fn compact((w, h): (f32, f32)) -> bool {
    w < if MOBILE { 1000.0 } else { 700.0 } || h < 500.0
}

/// A stack standing at `screens`, nothing moving.
fn stack(screens: &[Screen]) -> NavigationStackState<Screen> {
    let mut nav = NavigationStackState::new(screens[0]);
    for s in &screens[1..] {
        nav.push(*s);
    }
    nav.settle();
    nav
}

pub fn first_screens() -> NavigationStackState<Screen> {
    stack(&[Screen::List])
}

/// The menu, closed. It has one height: all of it shows.
pub fn menu_sheet() -> SheetState {
    SheetState::with_config(SheetConfig::default().detents(&[SheetDetent::Large]).large_fraction(MENU_FRACTION).desktop_presentation(SheetDesktopPresentation::Sheet))
}

/// How much of the screen the menu covers.
pub const MENU_FRACTION: f32 = 0.86;

impl App {
    /// The screens on the way to what is open, the list first.
    pub fn screens(&self) -> Vec<Screen> {
        let mut out = vec![Screen::List];
        let page = self.main_page();
        if page != Page::Library {
            out.push(Screen::Page(page));
        }
        if self.paper_open && self.page == Page::Library && self.selected_paper().is_some() {
            out.push(Screen::Paper);
        }
        out
    }

    /// The page under an open paper (what Back returns to), or the one that is open.
    pub fn main_page(&self) -> Page {
        if self.paper_open && self.page == Page::Library { self.back_to.unwrap_or(Page::Library) } else { self.page }
    }

    /// Show a page, from the menu or a link.
    pub fn go(&mut self, page: Page) {
        self.page = page;
        self.sections_open = false;
        let _ = self.menu.close();
        self.paper_open = false;
        self.back_to = None;
    }

    /// Show a paper, which on a phone is a screen of its own, over the page it was opened from.
    pub fn open_paper(&mut self, id: i64) {
        let from = self.main_page();
        self.open_paper_from(id, from);
    }

    pub fn open_paper_from(&mut self, id: i64, from: Page) {
        self.select(id);
        let _ = self.menu.close();
        self.paper_open = true;
        self.back_to = (from != Page::Library).then_some(from);
    }

    /// A screen was left: by its Back button, a swipe, or because what it shows is gone.
    pub fn leave_screen(&mut self, screen: Screen) {
        match screen {
            Screen::Paper => {
                self.sections_open = false;
                self.save_notes();
                self.paper_open = false;
                self.page = self.back_to.take().unwrap_or(Page::Library);
            }
            Screen::Page(_) => {
                self.page = Page::Library;
                self.back_to = None;
            }
            Screen::List => {}
        }
    }

    /// Put the stack where the app stands, without a slide (at launch).
    pub fn set_screens(&mut self) {
        self.nav = stack(&self.screens());
    }

    /// Slide to the screen that is open now, if the stack isn't there. Called each frame.
    pub fn keep_screens(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.nav.poll(self.now);
        let want = self.screens();
        if !self.compact.get() {
            if self.nav.entries() != want {
                self.set_screens();
            }
            return changed;
        }
        // A finger on the screen decides for itself.
        if matches!(self.nav.phase(), NavigationPhase::Swiping { .. }) {
            return changed;
        }
        while self.nav.depth() > want.len() {
            NavigationStack::pop(&mut self.nav, tx);
            changed = true;
        }
        // Another page from the menu takes the place of the one that was open.
        if self.nav.entries() != &want[..self.nav.depth()] {
            self.set_screens();
            changed = true;
        }
        while let Some(next) = want.get(self.nav.depth()) {
            NavigationStack::push(&mut self.nav, *next, tx);
            changed = true;
        }
        changed
    }

    /// Whether papers can be added here: a phone needs its home base first.
    pub fn can_add(&mut self) -> bool {
        if MOBILE && !self.on_home_base() {
            self.notify("Connect Papyrus to your home base first", true);
            return false;
        }
        true
    }
}

/// A link or a file another app opens Papyrus with (Share or Open in, on iOS).
pub fn open_url(s: &mut App, url: &str, _: &mut Tx) {
    if let Some(path) = file_path(url) {
        s.add_files(&[path]);
        s.set_filter(Filter::All);
    }
}

/// Papyrus came to the front or went behind. In front again, it looks for news at once: while
/// it was away nothing synced. Going behind it may not come back, so what was typed is kept.
pub fn visibility(s: &mut App, visible: bool, _: &mut Tx) {
    if visible {
        s.send(Cmd::SyncNow);
    } else {
        s.save_notes();
    }
}

/// A PDF another app handed over is a copy in Documents/Inbox, which is ours to clean up once
/// the library has it.
pub fn forget_handed_over(input: &str) {
    let path = std::path::Path::new(input);
    if MOBILE && path.parent().is_some_and(|d| d.ends_with("Documents/Inbox")) {
        let _ = std::fs::remove_file(path);
    }
}

/// `file:///a%20b.pdf` → `/a b.pdf`.
fn file_path(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file://")?;
    let path = &path[path.find('/')?..];
    let (mut out, bytes, mut i) = (Vec::new(), path.as_bytes(), 0);
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(String::from_utf8(out).ok()?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_links_become_paths() {
        assert_eq!(file_path("file:///var/Inbox/bwa%20mem%20%C3%A9.pdf"), Some("/var/Inbox/bwa mem é.pdf".into()));
        assert_eq!(file_path("file://localhost/a%2"), Some("/a%2".into()));
        assert_eq!(file_path("https://example.org/a.pdf"), None);
    }

    #[test]
    fn a_paper_opens_over_the_page_it_was_opened_from() {
        let paper = |id| papyrus_core::Paper { id, key: format!("p{id}"), ..Default::default() };
        let mut s = App::new("/nowhere".into(), crate::worker::Snapshot { papers: vec![paper(1), paper(2)], ..Default::default() });
        assert_eq!(s.screens(), [Screen::List], "the list, whatever the desktop has selected");
        s.go(Page::Ask);
        s.open_key("p2");
        assert_eq!((s.screens().len(), s.main_page(), s.selected), (3, Page::Ask, Some(2)));
        s.leave_screen(Screen::Paper);
        assert_eq!(s.screens(), [Screen::List, Screen::Page(Page::Ask)], "back to the answer it was cited in");
        s.leave_screen(Screen::Page(Page::Ask));
        assert_eq!((s.screens(), s.page), (vec![Screen::List], Page::Library), "every way back ends at the list");
        let _ = s.menu.open();
        s.set_filter(Filter::Starred);
        assert_eq!((s.screens(), s.menu.is_open()), (vec![Screen::List], false), "the menu closes on a choice");
    }
}
