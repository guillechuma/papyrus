//! Where you were: the page, the list's filter, the paper, its tab, how far down it you'd
//! scrolled and the PDF page, kept in the library's `.papyrus/ui.json` so a restart picks up
//! there. Headless runs (snapshots, scripts) neither read nor write it.

use crate::state::{App, Filter, Page, Tab};
use papyrus_core::ReadState;
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Seconds a change waits before it's written, so scrolling doesn't write every frame.
const SETTLE: f64 = 1.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    page: String,
    filter: String,
    /// The paper's key, which survives an export and import; ids don't.
    paper: Option<String>,
    /// Whether the paper was the screen showing, on a phone.
    open: bool,
    tab: usize,
    /// How far down the paper's page, in points (whole points, so tiny moves don't count).
    scroll: i32,
    /// The PDF page, from zero.
    pdf_page: usize,
}

fn file(root: &Path) -> PathBuf {
    root.join(".papyrus").join("ui.json")
}

const PAGES: [(Page, &str); 7] = [
    (Page::Library, "library"),
    (Page::Ask, "ask"),
    (Page::Tags, "tags"),
    (Page::Settings, "settings"),
    (Page::Feed, "feed"),
    (Page::Compare, "compare"),
    (Page::Queue, "queue"),
];

pub fn filter_name(f: &Filter) -> String {
    match f {
        Filter::All => "all".into(),
        Filter::Starred => "starred".into(),
        Filter::NeedsPdf => "needs-pdf".into(),
        Filter::Unread => "unread".into(),
        Filter::Attention => "attention".into(),
        Filter::Collection(id) => format!("collection:{id}"),
        Filter::Tag(t) => format!("tag:{t}"),
        Filter::Reading(r) => format!("reading:{}", r.as_str()),
    }
}

fn parse_filter(s: &str) -> Option<Filter> {
    Some(match s.split_once(':') {
        Some(("collection", id)) => Filter::Collection(id.parse().ok()?),
        Some(("tag", t)) => Filter::Tag(t.to_owned()),
        Some(("reading", r)) => Filter::Reading(ReadState::parse(r)),
        _ => match s {
            "starred" => Filter::Starred,
            "needs-pdf" => Filter::NeedsPdf,
            "unread" => Filter::Unread,
            "attention" => Filter::Attention,
            _ => Filter::All,
        },
    })
}

impl App {
    fn place(&self) -> Place {
        Place {
            page: PAGES.iter().find(|(p, _)| *p == self.page).map_or("library", |(_, n)| n).to_owned(),
            filter: filter_name(&self.filter),
            paper: self.selected_paper().map(|p| p.key.clone()),
            open: (self.compact.get() || self.single_pane()) && self.screens().contains(&crate::phone::Screen::Paper),
            tab: self.tab.index(),
            scroll: self.detail_scroll.get().1.round() as i32,
            pdf_page: if self.pdf_for.is_some() && self.pdf_for == self.selected { self.pdf.current_page() } else { 0 },
        }
    }

    /// Go back to where the last run left off. Anything that no longer exists (a paper
    /// removed, a tag renamed) falls back to the usual start.
    pub fn restore_place(&mut self) {
        self.place_on = true;
        let Some(p) = std::fs::read(file(&self.root)).ok().and_then(|b| serde_json::from_slice::<Place>(&b).ok()) else { return };
        if let Some(f) = parse_filter(&p.filter) {
            let exists = match &f {
                Filter::Collection(id) => self.snap.collections.iter().any(|c| c.id == *id),
                Filter::Tag(t) => self.snap.tags.iter().any(|x| x.tag == *t),
                _ => true,
            };
            if exists {
                self.filter = f;
            }
        }
        if let Some(id) = p.paper.as_deref().and_then(|k| self.by_key(k)).map(|x| x.id) {
            if !self.visible().iter().any(|x| x.id == id) {
                self.filter = Filter::All;
            }
            self.select(id);
            self.paper_open = p.open;
            self.tab = Tab::ALL.get(p.tab).copied().unwrap_or(Tab::Overview);
            if self.tab == Tab::Pdf {
                self.sync_pdf();
                // The viewer takes a page only once it has laid the document out.
                self.pdf_back = Some((p.pdf_page, self.now + 5.0));
            } else if p.scroll > 0 {
                self.scroll_back = Some(p.scroll as f32);
            }
        }
        // The page last, since selecting a paper shows the library.
        self.page = PAGES.iter().find(|(_, n)| *n == p.page).map_or(Page::Library, |(pg, _)| *pg);
        self.place_saved = Some(self.place());
    }

    /// Back to the same paper after its pane was unmounted, not a tab change.
    pub fn restore_tab_scroll(&mut self, tx: &mut Tx) {
        let y = self.tab_scrolls[self.tab.index()];
        if y > 0.0 && self.tab_shown == self.selected.map(|id| (id, self.tab)) {
            tx.scroll_to("detail-scroll", 0.0, y);
        }
    }

    /// Called each frame: each tab of a paper is where you left it, and another paper starts at
    /// its top.
    pub fn keep_tab_scroll(&mut self, tx: &mut Tx) {
        let now = self.selected.map(|id| (id, self.tab));
        if now == self.tab_shown {
            if let (Some(at), y) = self.detail_scroll.get() {
                if Some(at) == now {
                    self.tab_scrolls[at.1.index()] = y;
                }
            }
            return;
        }
        let before = std::mem::replace(&mut self.tab_shown, now);
        // The first one is where the last run left off.
        let (Some(before), Some((id, tab))) = (before, now) else { return };
        if before.0 != id {
            self.tab_scrolls = [0.0; 7];
        }
        tx.scroll_to("detail-scroll", 0.0, self.tab_scrolls[tab.index()]);
    }

    /// Called each frame: scroll back once the page is laid out, and write the place a moment
    /// after it last changed.
    pub fn keep_place(&mut self, tx: &mut Tx) {
        if !self.place_on {
            return;
        }
        if let Some(y) = self.scroll_back.take() {
            tx.scroll_to("detail-scroll", 0.0, y);
        }
        if let Some((page, until)) = self.pdf_back {
            if self.pdf.page_count() > 0 && self.pdf.viewport()[1] > 0.0 {
                self.pdf.go_to_page(page);
                self.forget_pdf_places();
                self.pdf_back = None;
            } else if self.now < until && self.tab == Tab::Pdf {
                // Until it has, the place would read as page one: don't write it.
                return;
            } else {
                self.pdf_back = None;
            }
        }
        let now = self.place();
        if self.place_saved.as_ref() == Some(&now) {
            self.place_due = None;
            return;
        }
        match self.place_due {
            None => {
                self.place_due = Some(self.now + SETTLE);
                tx.wake_at(self.now + SETTLE);
            }
            Some(due) if self.now >= due => {
                if let Ok(json) = serde_json::to_vec_pretty(&now) {
                    let path = file(&self.root);
                    let tmp = path.with_extension("json.tmp");
                    if std::fs::write(&tmp, json).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
                self.place_saved = Some(now);
                self.place_due = None;
            }
            Some(due) => tx.wake_at(due),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_round_trip() {
        for f in [
            Filter::All,
            Filter::Starred,
            Filter::NeedsPdf,
            Filter::Unread,
            Filter::Attention,
            Filter::Collection(7),
            Filter::Tag("rna-seq".into()),
            Filter::Reading(ReadState::ToRead),
        ] {
            assert_eq!(parse_filter(&filter_name(&f)), Some(f));
        }
    }
}
