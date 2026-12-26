//! The window on a home base: which commands become edits and requests sent to it, and how the
//! window shows where it stands. The syncing itself is `papyrus_core::homebase`.

use crate::state::App;
use crate::theme::{ago, g};
use crate::worker::Cmd;
use anyhow::{Context, Result};
use papyrus_core::Library;
use papyrus_core::homebase::{HomeState, Reading};
use papyrus_core::sync::Op;

/// What the home base is sent for a command, or the command back when it is this device's own
/// business (searching, exporting, showing figures…).
pub fn ops(lib: &Library, cmd: Cmd) -> Result<std::result::Result<Vec<Op>, Cmd>> {
    let key = |id: i64| -> Result<String> { Ok(lib.db.paper(id)?.key) };
    let keys = |ids: Vec<i64>| -> Vec<String> { ids.into_iter().filter_map(|id| key(id).ok()).collect() };
    let collection = |id: i64| -> Result<String> { lib.db.collections()?.into_iter().find(|c| c.id == id).map(|c| c.name).context("That collection is gone") };
    let highlight = |id: i64| -> Result<String> { lib.db.highlight_uid(id)?.context("That highlight is gone") };
    let feed = |id: i64| -> Result<String> { lib.db.feeds()?.into_iter().find(|f| f.id == id).map(|f| f.query).context("That topic is gone") };
    let dismiss = |item: i64| -> Result<Op> {
        let (query, ident) = lib.db.feed_identity(item)?.context("That paper is gone")?;
        Ok(Op::DismissFeedItem { query, ident })
    };
    Ok(Ok(match cmd {
        Cmd::Read(ids) => vec![Op::Read { keys: keys(ids) }],
        Cmd::Retry(id) => vec![Op::Read { keys: vec![key(id)?] }],
        Cmd::Reread(id, model, effort) => vec![Op::Reread { key: key(id)?, model, effort }],
        Cmd::Stop(id) => vec![Op::Stop { key: key(id)? }],
        Cmd::Unqueue(ids) => vec![Op::Unqueue { keys: keys(ids) }],
        Cmd::ReadNext(id) => vec![Op::ReadNext { key: key(id)? }],
        Cmd::Pause(paused) => vec![Op::Pause { paused }],
        Cmd::Delete(ids) => keys(ids).into_iter().map(|key| Op::RemovePaper { key }).collect(),
        Cmd::Star(id, on) => vec![Op::Star { key: key(id)?, on }],
        Cmd::SetReadState(id, state) => vec![Op::SetReadState { key: key(id)?, state }],
        Cmd::SaveNotes(id, notes, base) => vec![Op::SetNotes { key: key(id)?, notes, base: Some(base) }],
        Cmd::AddTag(id, tag) => vec![Op::AddTag { key: key(id)?, tag }],
        Cmd::RemoveTag(id, tag) => vec![Op::RemoveTag { key: key(id)?, tag }],
        Cmd::RenameTag(from, to) => vec![Op::RenameTag { from, to }],
        Cmd::DeleteTag(tag) => vec![Op::DeleteTag { tag }],
        Cmd::NewCollection(name, paper) => {
            let name = name.trim().to_string();
            let mut v = vec![Op::AddCollection { name: name.clone() }];
            if let Some(id) = paper {
                v.push(Op::SetInCollection { key: key(id)?, collection: name, inside: true });
            }
            v
        }
        Cmd::SetInCollection(id, c, inside) => vec![Op::SetInCollection { key: key(id)?, collection: collection(c)?, inside }],
        Cmd::DeleteCollection(c) => vec![Op::DeleteCollection { name: collection(c)? }],
        Cmd::AddHighlight(id, page, quote, comment) => {
            vec![Op::AddHighlight { key: key(id)?, id: lib.db.new_uid()?, page, quote, comment, created_at: papyrus_core::db::now() }]
        }
        Cmd::SetHighlightComment(h, comment) => vec![Op::SetHighlightComment { id: highlight(h)?, comment }],
        Cmd::DeleteHighlight(h) => vec![Op::DeleteHighlight { id: highlight(h)? }],
        Cmd::DeleteComparison(papers, focus) => vec![Op::DeleteComparison { papers, focus }],
        Cmd::RestoreSummary(version, id) => {
            let v = lib.db.summary_versions(id)?.into_iter().find(|v| v.id == version).context("That earlier reading is gone")?;
            vec![Op::RestoreReading { key: key(id)?, created_at: v.created_at }]
        }
        Cmd::AddFeed(query, sources) => vec![Op::AddFeed { query: query.trim().to_string(), sources }],
        Cmd::DeleteFeed(id) => vec![Op::DeleteFeed { query: feed(id)? }],
        Cmd::CheckFeeds(_) => vec![Op::CheckFeeds],
        Cmd::AddFromFeed(item, ident) => vec![Op::AddPaper { input: ident }, dismiss(item)?],
        Cmd::DismissFeedItem(item) => vec![dismiss(item)?],
        Cmd::MarkFeedsSeen => vec![Op::MarkFeedsSeen],
        other => return Ok(Err(other)),
    }))
}

/// How the home base stands, in a few words: its glyph, the line, and whether something is wrong.
pub fn line(h: &HomeState) -> (&'static str, String, bool) {
    let waiting = match h.waiting.len() {
        0 => String::new(),
        n => format!(", {n} waiting"),
    };
    if h.syncing {
        (g::REFRESH, "Home base: syncing…".into(), false)
    } else if h.error.is_some() {
        let what = if h.reached { "Home base: sync failed" } else { "Home base: can't reach it" };
        (g::WARN, format!("{what}{waiting}"), true)
    } else if h.reached {
        (g::HOME, format!("Home base: synced{waiting}"), false)
    } else {
        (g::HOME, "Home base: connecting…".into(), false)
    }
}

/// When this copy last matched the home base's.
pub fn synced(h: &HomeState) -> String {
    if h.synced_at == 0 { "Not synced yet".into() } else { format!("Last synced {}", ago(h.synced_at)) }
}

impl App {
    /// Whether this library syncs with a home base, which then does all the reading.
    pub fn on_home_base(&self) -> bool {
        !self.snap.config.home_base.trim().is_empty()
    }

    /// What reads papers and with what: this device's settings, or the home base's.
    pub fn describe_reader(&self) -> String {
        match (self.on_home_base(), self.home.status.reader.is_empty()) {
            (false, _) => self.snap.config.describe_reader(),
            (true, false) => {
                let r = self.reading_now();
                format!("{} on the home base", papyrus_core::agent::describe(self.reading_harness(), &r.model, &r.effort))
            }
            (true, true) => "the home base".into(),
        }
    }

    pub fn reading_harness(&self) -> papyrus_core::Harness {
        if self.on_home_base() && !self.home.status.harness.is_empty() {
            papyrus_core::Harness::parse(&self.home.status.harness)
        } else {
            self.snap.config.harness()
        }
    }

    /// How papers are read from now on: this device's settings, or the home base's.
    pub fn reading_now(&self) -> Reading {
        let (model, effort) = self.reading_defaults();
        let show_figures = if self.on_home_base() { self.home.status.show_figures } else { self.snap.config.show_figures };
        Reading { harness: self.reading_harness().as_str().into(), model, effort, show_figures }
    }

    /// Change it, here or on the home base. It shows at once.
    pub fn set_reading_to(&mut self, change: impl FnOnce(&mut Reading)) {
        let mut r = self.reading_now();
        change(&mut r);
        if self.on_home_base() {
            let now = &mut self.home.status;
            now.harness = r.harness.clone();
            (now.model, now.effort, now.show_figures) = (r.model.clone(), r.effort.clone(), r.show_figures);
            self.send(Cmd::SetReading(r));
            return;
        }
        let c = &mut self.snap.config;
        // The others' models are typed in Settings, and saved from there.
        if c.harness() == papyrus_core::Harness::Claude {
            c.model = r.model;
        }
        (c.effort, c.show_figures) = (r.effort, r.show_figures);
        self.save_settings();
    }

    /// The model and effort a reading gets unless asked otherwise.
    pub fn reading_defaults(&self) -> (String, String) {
        if self.on_home_base() && !self.home.status.harness.is_empty() {
            (self.home.status.model.clone(), self.home.status.effort.clone())
        } else {
            (self.snap.config.reading_model(), self.snap.config.reading_effort())
        }
    }

    /// What a paper on its way to being read says of itself.
    pub fn progress_line(&self, p: &papyrus_core::Paper) -> String {
        let told = self.progress.get(&p.id).cloned().or_else(|| p.status_detail.clone().filter(|d| p.status.busy() && !d.is_empty()));
        told.unwrap_or_else(|| p.status.label().to_string())
    }
}
