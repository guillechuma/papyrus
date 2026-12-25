//! Decide what fits in the library after the resizable sidebar takes its share.
//! A narrow desktop keeps its native titlebar, keyboard shortcuts and status bar.
use crate::state::{App, Page};
use rune::{El, col};

/// Consistent gutters and section rhythm, with a tighter measure for long-form reading.
pub(super) fn page_column(compact: bool, max_width: f32) -> El {
    col().w_full().max_w(max_width)
        .px(if compact { 16.0 } else { 32.0 })
        .pt(if compact { 16.0 } else { 24.0 })
        .pb(48.0)
        .gap(crate::theme::SECTION_GAP)
}

impl App {
    fn workspace_width(&self) -> f32 {
        let sidebar = if self.sidebar.is_open() && !self.reading { self.sidebar.width() } else { 0.0 };
        self.width.get() - sidebar
    }

    pub(super) fn list_width(&self) -> f32 {
        (self.workspace_width() * 0.34).clamp(310.0, 390.0)
    }

    pub fn single_pane(&self) -> bool {
        !self.compact.get() && self.workspace_width() < 960.0 && !self.snap.papers.is_empty()
    }

    pub fn paper_alone(&self) -> bool {
        self.single_pane() && self.page == Page::Library && self.paper_open && self.selected_paper().is_some()
    }

    /// A narrow window unmounts the list. Return keyboard focus to its virtual row.
    pub fn back_from_paper(&mut self, tx: &mut rune::Tx) {
        self.leave_screen(crate::phone::Screen::Paper);
        if self.page == Page::Library && tx.focus_visible() && let Some(id) = self.selected {
            let key = format!("paper-{id}");
            tx.scroll_into_view_in("paper-list", key.clone());
            tx.focus_when_shown(key, true);
        }
    }

    pub(super) fn detail_width(&self) -> f32 {
        if self.compact.get() || self.reading {
            self.width.get()
        } else if self.single_pane() {
            self.workspace_width()
        } else {
            self.workspace_width() - self.list_width()
        }
    }
}
