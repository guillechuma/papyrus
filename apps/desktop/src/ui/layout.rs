//! Decide what fits in the library after the resizable sidebar takes its share.
//! A narrow desktop keeps its native titlebar, keyboard shortcuts and status bar.
use crate::state::{App, Page};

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
