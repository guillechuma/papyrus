//! The UI's read model. Indexes belong to one snapshot and are built only as needed.

use papyrus_core::{Collection, Comparison, Config, Conversation, Feed, FeedItem, Highlight, Library, LinkView, Paper, Summary, TagCount};
use std::cell::OnceCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
pub struct FeedQuery {
    pub topic: Option<i64>,
    pub page: usize,
}

#[derive(Clone, Default)]
pub struct FeedPage {
    pub query: FeedQuery,
    pub items: Vec<FeedItem>,
    pub more: bool,
}

impl FeedQuery {
    pub fn load(self, lib: &Library) -> anyhow::Result<FeedPage> {
        const SIZE: usize = 150;
        let mut items = lib.db.feed_page(self.topic, self.page * SIZE, SIZE + 1)?;
        let more = items.len() > SIZE;
        items.truncate(SIZE);
        Ok(FeedPage { query: self, items, more })
    }
}

#[derive(Default)]
pub struct Snapshot {
    /// Display rows. Use `summary` for their lazily decoded readings.
    pub papers: Vec<Paper>,
    pub summaries: HashMap<i64, papyrus_core::db::DeferredSummary>,
    pub indexes: Indexes,
    pub tags: Vec<TagCount>,
    pub collections: Vec<Collection>,
    pub links: HashMap<i64, Vec<LinkView>>,
    pub highlights: HashMap<i64, Vec<Highlight>>,
    /// Citations between library papers: `(citing, cited)`.
    pub citations: Vec<(i64, i64)>,
    pub feeds: Vec<Feed>,
    pub feed: FeedPage,
    pub comparisons: Vec<Comparison>,
    /// Questions asked, with their answers.
    pub answers: Vec<Conversation>,
    pub config: Config,
}

impl Snapshot {
    pub fn summary<'a>(&'a self, p: &'a Paper) -> Option<&'a Summary> {
        p.summary.as_ref().or_else(|| self.summaries.get(&p.id)?.get())
    }

    pub fn position(&self, id: i64) -> Option<usize> {
        self.indexes.positions.get_or_init(|| self.papers.iter().enumerate().map(|(i, p)| (p.id, i)).collect()).get(&id).copied()
    }

    pub fn by_key(&self, key: &str) -> Option<&Paper> {
        let keys = self.indexes.keys.get_or_init(|| self.papers.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect());
        keys.get(key).map(|&i| &self.papers[i])
    }

    /// Keep library order when both a same-work link and a title match exist.
    pub fn twin(&self, p: &Paper) -> Option<&Paper> {
        let linked = self.links.get(&p.id).into_iter().flatten()
            .filter(|l| l.relation == "same-work" && l.other_id != p.id)
            .filter_map(|l| self.position(l.other_id))
            .min();
        let same = self.indexes.twins.get_or_init(|| title_twins(&self.papers)).get(&p.id).copied();
        linked.into_iter().chain(same).min().map(|i| &self.papers[i])
    }

    pub fn load(lib: &Library) -> anyhow::Result<Snapshot> {
        Self::with_feed(lib, FeedQuery::default())
    }

    pub fn with_feed(lib: &Library, query: FeedQuery) -> anyhow::Result<Snapshot> {
        let (papers, summaries) = lib.db.papers_for_display()?;
        let links = lib.db.all_links()?;
        let mut highlights: HashMap<i64, Vec<Highlight>> = HashMap::new();
        for h in lib.db.all_highlights()? {
            highlights.entry(h.paper_id).or_default().push(h);
        }
        Ok(Snapshot {
            papers,
            summaries,
            indexes: Default::default(),
            tags: lib.db.tag_counts()?,
            collections: lib.db.collections()?,
            links,
            highlights,
            citations: lib.db.citations()?,
            feeds: lib.db.feeds()?,
            feed: query.load(lib)?,
            comparisons: lib.comparisons(),
            answers: lib.answers(),
            config: lib.config.clone(),
        })
    }
}

/// Personal edits never change these fields. Replacing the list or removing a
/// row during the undo window invalidates all positional indexes together.
#[derive(Default)]
pub struct Indexes {
    positions: OnceCell<HashMap<i64, usize>>,
    keys: OnceCell<HashMap<String, usize>>,
    twins: OnceCell<HashMap<i64, usize>>,
    pub palette: OnceCell<Vec<crate::keys::PaperSearch>>,
}

/// Keep only actual duplicates after grouping, not a second copy of every title.
fn title_twins(papers: &[Paper]) -> HashMap<i64, usize> {
    let mut first = HashMap::new();
    let mut twins = HashMap::new();
    for (i, p) in papers.iter().enumerate() {
        let Some(author) = p.authors.first().and_then(|a| a.split_whitespace().last()) else { continue };
        let title = papyrus_core::fetch::plain_title(&p.title);
        if title.split(' ').take(3).count() < 3 {
            continue;
        }
        let other = *first.entry((author.to_lowercase(), title)).or_insert(i);
        if other != i {
            twins.entry(papers[other].id).or_insert(i);
            twins.insert(p.id, other);
        }
    }
    twins
}
