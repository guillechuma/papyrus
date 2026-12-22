//! Removals that can be taken back. A removal hides the thing at once and happens a few seconds
//! later, unless Undo (or ⌘Z) comes first. Quitting in between removes nothing.

use crate::state::App;
use crate::worker::Cmd;

/// How long Undo is offered.
pub const SECONDS: f64 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Undoable {
    Paper(i64),
    FeedItem(i64),
    Feed(i64),
    Tag(String),
    Collection(i64),
    Highlight(i64),
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub what: Undoable,
    /// "Removed “DESeq2”".
    pub label: String,
    pub at: f64,
}

impl App {
    /// Remove something, offering Undo first.
    pub fn remove(&mut self, what: Undoable, label: impl Into<String>) {
        self.commit_removal();
        if let Undoable::Paper(id) = what
            && self.selected == Some(id)
        {
            // On to the next paper in the list, else the one before.
            let ids: Vec<i64> = self.visible().iter().map(|p| p.id).collect();
            let at = ids.iter().position(|x| *x == id).unwrap_or(0);
            self.selected = ids.get(at + 1).or(at.checked_sub(1).and_then(|i| ids.get(i))).copied();
            self.reading = false;
            self.paper_open = false;
            self.load_notes();
        }
        if matches!(what, Undoable::FeedItem(id) if self.feed_at == Some(id)) {
            self.feed_at = None;
        }
        self.undo = Some(Pending { what, label: label.into(), at: self.now + SECONDS });
        self.hide_removed();
    }

    /// Take the pending removal back.
    pub fn undo_removal(&mut self) {
        if let Some(p) = self.undo.take() {
            if let Undoable::Paper(id) = p.what {
                self.selected = Some(id);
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
            Undoable::Paper(id) => Cmd::Delete(id),
            Undoable::FeedItem(id) => Cmd::DismissFeedItem(id),
            Undoable::Feed(id) => Cmd::DeleteFeed(id),
            Undoable::Tag(t) => Cmd::DeleteTag(t),
            Undoable::Collection(id) => Cmd::DeleteCollection(id),
            Undoable::Highlight(id) => Cmd::DeleteHighlight(id),
        });
    }

    /// Keep what waits to be removed out of the snapshot, which the workers send whole.
    pub fn hide_removed(&mut self) {
        let Some(p) = &self.undo else { return };
        let snap = &mut self.snap;
        match &p.what {
            Undoable::Paper(id) => {
                // Its tags and collections count one fewer.
                if let Some(p) = snap.papers.iter().find(|x| x.id == *id) {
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
                snap.papers.retain(|x| x.id != *id);
                snap.links.remove(id);
                for l in snap.links.values_mut() {
                    l.retain(|x| x.other_id != *id);
                }
                snap.citations.retain(|(a, b)| a != id && b != id);
            }
            Undoable::FeedItem(id) => snap.feed_items.retain(|x| x.id != *id),
            Undoable::Feed(id) => {
                snap.feeds.retain(|x| x.id != *id);
                snap.feed_items.retain(|x| x.feed_id != *id);
            }
            Undoable::Tag(t) => {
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
        }
    }
}
