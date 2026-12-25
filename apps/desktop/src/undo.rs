//! Removals that can be taken back. A removal hides the thing at once and happens a few seconds
//! later, unless Undo (or ⌘Z) comes first. Quitting in between removes nothing.

use crate::state::App;
use crate::worker::Cmd;

/// How long Undo is offered, and for several papers at once.
pub const SECONDS: f64 = 6.0;
const SECONDS_FOR_SEVERAL: f64 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Undoable {
    Papers(Vec<i64>),
    FeedItem(i64),
    Feed(i64),
    Tag(String),
    Collection(i64),
    Highlight(i64),
    /// A saved comparison: its papers' keys and its focus.
    Comparison(Vec<String>, String),
    /// A saved conversation, by its file.
    Answer(std::path::PathBuf),
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub what: Undoable,
    /// "Removed “DESeq2”".
    pub label: String,
    pub at: f64,
    /// The paper that was open, if it is among them.
    open: Option<i64>,
}

impl App {
    /// Remove papers from the library, offering Undo first.
    pub fn remove_papers(&mut self, ids: Vec<i64>) {
        let label = match ids[..] {
            [] => return,
            [id] => match self.paper(id) {
                Some(p) => format!("Removed “{}”", crate::ui::detail::short(p.display_title())),
                None => return,
            },
            _ => format!("Removed {} papers", ids.len()),
        };
        self.remove(Undoable::Papers(ids), label);
    }

    /// Remove something, offering Undo first.
    pub fn remove(&mut self, what: Undoable, label: impl Into<String>) {
        self.commit_removal();
        let mut open = None;
        let mut seconds = SECONDS;
        if let Undoable::Papers(gone) = &what {
            if gone.len() > 1 {
                seconds = SECONDS_FOR_SEVERAL;
            }
            self.picked.retain(|id| !gone.contains(id));
            open = self.selected.filter(|id| gone.contains(id));
            if let Some(id) = open {
                // On to the next paper in the list that stays, else the one before.
                let ids: Vec<i64> = self.visible().iter().map(|p| p.id).collect();
                let at = ids.iter().position(|x| *x == id).unwrap_or(0);
                self.selected = ids.iter().skip(at + 1).chain(ids.iter().take(at).rev()).find(|x| !gone.contains(x)).copied();
                self.reading = false;
                self.paper_open = false;
                self.load_notes();
            }
        }
        if matches!(what, Undoable::FeedItem(id) if self.feed_at == Some(id)) {
            self.feed_at = None;
        }
        self.undo = Some(Pending { what, label: label.into(), at: self.now + seconds, open });
        self.hide_removed();
    }

    /// Take the pending removal back.
    pub fn undo_removal(&mut self) {
        if let Some(p) = self.undo.take() {
            if p.open.is_some() {
                self.selected = p.open;
            }
            // The snapshot without it comes back with it.
            self.send(Cmd::Refresh);
            let mut label = p.label;
            if let Some(first) = label.get(..1) {
                label = format!("{}{}", first.to_lowercase(), &label[1..]);
            }
            self.notify(format!("Undone: {label}"), false);
        }
    }

    /// Do the pending removal now.
    pub fn commit_removal(&mut self) {
        let Some(p) = self.undo.take() else { return };
        self.send(match p.what {
            Undoable::Papers(ids) => Cmd::Delete(ids),
            Undoable::FeedItem(id) => Cmd::DismissFeedItem(id),
            Undoable::Feed(id) => Cmd::DeleteFeed(id),
            Undoable::Tag(t) => Cmd::DeleteTag(t),
            Undoable::Collection(id) => Cmd::DeleteCollection(id),
            Undoable::Highlight(id) => Cmd::DeleteHighlight(id),
            Undoable::Comparison(papers, focus) => Cmd::DeleteComparison(papers, focus),
            Undoable::Answer(path) => Cmd::DeleteAnswer(path),
        });
    }

    /// A page can also arrive on its own while a dismissal is pending.
    pub fn hide_removed_feed_items(&mut self) {
        match self.undo.as_ref().map(|p| &p.what) {
            Some(Undoable::FeedItem(id)) => self.snap.feed.items.retain(|x| x.id != *id),
            Some(Undoable::Feed(id)) => self.snap.feed.items.retain(|x| x.feed_id != *id),
            _ => {}
        }
    }

    /// Keep what waits to be removed out of the snapshot, which the workers send whole.
    pub fn hide_removed(&mut self) {
        let Some(p) = &self.undo else { return };
        let snap = &mut self.snap;
        match &p.what {
            Undoable::Papers(ids) => {
                // Their tags and collections count fewer.
                for p in snap.papers.iter().filter(|x| ids.contains(&x.id)) {
                    for t in &mut snap.tags {
                        if p.tags.contains(&t.tag) {
                            t.count = t.count.saturating_sub(1);
                        }
                    }
                    for c in &mut snap.collections {
                        if p.collections.contains(&c.name) {
                            c.count = c.count.saturating_sub(1);
                        }
                    }
                    snap.tags.retain(|t| t.count > 0);
                }
                snap.papers.retain(|x| !ids.contains(&x.id));
                snap.indexes = Default::default();
                snap.links.retain(|id, _| !ids.contains(id));
                for l in snap.links.values_mut() {
                    l.retain(|x| !ids.contains(&x.other_id));
                }
                snap.citations.retain(|(a, b)| !ids.contains(a) && !ids.contains(b));
            }
            Undoable::FeedItem(id) => {
                if let Some(item) = snap.feed.items.iter().find(|it| it.id == *id && !it.seen)
                    && let Some(feed) = snap.feeds.iter_mut().find(|f| f.id == item.feed_id)
                {
                    feed.unseen = feed.unseen.saturating_sub(1);
                }
            }
            Undoable::Feed(id) => {
                snap.feeds.retain(|x| x.id != *id);
            }
            Undoable::Tag(t) => {
                snap.indexes.palette.take();
                snap.tags.retain(|x| x.tag != *t);
                for p in &mut snap.papers {
                    p.tags.retain(|x| x != t);
                }
            }
            Undoable::Collection(id) => {
                if let Some(name) = snap.collections.iter().find(|c| c.id == *id).map(|c| c.name.clone()) {
                    for p in &mut snap.papers {
                        p.collections.retain(|x| *x != name);
                    }
                }
                snap.collections.retain(|c| c.id != *id);
            }
            Undoable::Highlight(id) => {
                for hs in snap.highlights.values_mut() {
                    hs.retain(|h| h.id != *id);
                }
            }
            Undoable::Answer(path) => snap.answers.retain(|c| c.path != *path),
            Undoable::Comparison(papers, focus) => snap.comparisons.retain(|c| c.papers != *papers || c.focus != *focus),
        }
        self.hide_removed_feed_items();
    }
}
