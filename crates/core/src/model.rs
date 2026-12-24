//! The library's records: papers, the agent's structured reading of one, and links between them.

use serde::{Deserialize, Serialize};

/// Where a paper is in the pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Queued,
    Fetching,
    Extracting,
    Summarizing,
    Ready,
    /// The record has metadata but no open-access full text was found.
    NeedsPdf,
    Failed,
    /// Imported, waiting for the person to have Claude read it.
    Unread,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Queued => "queued",
            Status::Fetching => "fetching",
            Status::Extracting => "extracting",
            Status::Summarizing => "summarizing",
            Status::Ready => "ready",
            Status::NeedsPdf => "needs-pdf",
            Status::Failed => "failed",
            Status::Unread => "unread",
        }
    }

    pub fn parse(s: &str) -> Status {
        match s {
            "queued" => Status::Queued,
            "fetching" => Status::Fetching,
            "extracting" => Status::Extracting,
            "summarizing" => Status::Summarizing,
            "ready" => Status::Ready,
            "needs-pdf" => Status::NeedsPdf,
            "unread" => Status::Unread,
            _ => Status::Failed,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Queued => "Queued",
            Status::Fetching => "Fetching",
            Status::Extracting => "Extracting text",
            Status::Summarizing => "Summarizing",
            Status::Ready => "Ready",
            Status::NeedsPdf => "Needs PDF",
            Status::Failed => "Failed",
            Status::Unread => "Not read yet",
        }
    }

    /// Work is under way (or waiting to start).
    pub fn busy(self) -> bool {
        matches!(self, Status::Queued | Status::Fetching | Status::Extracting | Status::Summarizing)
    }
}

/// Where the person is with a paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReadState {
    /// Not marked.
    #[default]
    None,
    ToRead,
    Reading,
    Read,
}

impl ReadState {
    pub const MARKED: [ReadState; 3] = [ReadState::ToRead, ReadState::Reading, ReadState::Read];

    pub fn as_str(self) -> &'static str {
        match self {
            ReadState::None => "",
            ReadState::ToRead => "to-read",
            ReadState::Reading => "reading",
            ReadState::Read => "read",
        }
    }

    pub fn parse(s: &str) -> ReadState {
        match s {
            "to-read" => ReadState::ToRead,
            "reading" => ReadState::Reading,
            "read" => ReadState::Read,
            _ => ReadState::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReadState::None => "Not marked",
            ReadState::ToRead => "To read",
            ReadState::Reading => "Reading",
            ReadState::Read => "Read",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paper {
    pub id: i64,
    /// Citation key, also the note's and the PDF's file name: `smith2023crispr`.
    pub key: String,
    pub doi: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: Option<String>,
    pub abstract_: Option<String>,
    pub url: Option<String>,
    /// Path of the PDF relative to the library root.
    pub pdf: Option<String>,
    /// Where the full text came from: `unpaywall`, `arxiv`, `europepmc-xml`, `local`...
    pub source: Option<String>,
    pub status: Status,
    pub status_detail: Option<String>,
    pub summary: Option<Summary>,
    pub user_notes: String,
    pub starred: bool,
    pub read_state: ReadState,
    pub added_at: i64,
    pub updated_at: i64,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
}

impl Default for Status {
    fn default() -> Self {
        Status::Queued
    }
}

impl Paper {
    /// A BibTeX entry, keyed by the citation key.
    pub fn bibtex(&self) -> String {
        let esc = |s: &str| s.replace('{', "\\{").replace('}', "\\}");
        let arxiv = self.doi.as_deref().and_then(|d| {
            let l = d.to_ascii_lowercase();
            l.strip_prefix("10.48550/arxiv.").map(|_| d[15..].to_string())
        });
        let kind = if arxiv.is_some() || self.venue.is_none() { "misc" } else { "article" };
        let mut f: Vec<(&str, String)> = vec![("title", format!("{{{}}}", esc(self.display_title())))];
        if !self.authors.is_empty() {
            f.push(("author", esc(&self.authors.join(" and "))));
        }
        if let Some(y) = self.year {
            f.push(("year", y.to_string()));
        }
        match (&arxiv, &self.venue) {
            (Some(id), _) => {
                f.push(("eprint", id.clone()));
                f.push(("archivePrefix", "arXiv".into()));
            }
            (None, Some(v)) => f.push(("journal", esc(v))),
            _ => {}
        }
        if let Some(d) = &self.doi {
            f.push(("doi", d.clone()));
        }
        if let Some(u) = &self.url {
            f.push(("url", u.clone()));
        }
        let body: Vec<String> = f.iter().map(|(k, v)| format!("  {k} = {{{v}}}")).collect();
        format!("@{kind}{{{},\n{}\n}}\n", self.key, body.join(",\n"))
    }

    /// "Smith, Jones et al." style.
    pub fn author_line(&self) -> String {
        let last = |a: &String| a.rsplit(' ').next().unwrap_or(a).to_string();
        match self.authors.len() {
            0 => String::new(),
            1 => last(&self.authors[0]),
            2 => format!("{} & {}", last(&self.authors[0]), last(&self.authors[1])),
            _ => format!("{} et al.", last(&self.authors[0])),
        }
    }

    pub fn display_title(&self) -> &str {
        if self.title.is_empty() { self.doi.as_deref().unwrap_or(&self.key) } else { &self.title }
    }
}

/// The agent's structured reading of a paper. Every field is optional on read so older or
/// partial summaries still load.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: String,
    pub doi: String,
    pub paper_type: String,
    pub field: String,
    pub tldr: String,
    pub research_question: String,
    pub summary: String,
    pub key_findings: Vec<Finding>,
    pub methods: Methods,
    /// Addresses of the paper's own code; none in readings from before it was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<Vec<String>>,
    pub results: String,
    pub key_numbers: Vec<KeyNumber>,
    pub equations: Vec<Equation>,
    pub conclusions: String,
    pub strengths: Vec<String>,
    pub limitations: Vec<String>,
    pub future_directions: Vec<String>,
    pub significance: String,
    pub glossary: Vec<Term>,
    pub tags: Vec<String>,
    pub related: Vec<Related>,
    /// Model that wrote it, and when (unix seconds).
    pub model: String,
    /// The thinking effort it was read with.
    pub effort: String,
    pub generated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Finding {
    pub finding: String,
    pub evidence: String,
    /// A short passage from the first PDF page cited in the evidence, if matched.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub excerpt: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Methods {
    pub overview: String,
    pub study_design: String,
    pub techniques: Vec<String>,
    pub datasets: Vec<String>,
    pub organisms_or_systems: Vec<String>,
    pub sample_size: String,
    pub statistics: String,
    pub software: Vec<String>,
    pub data_code_availability: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyNumber {
    pub value: String,
    pub meaning: String,
}

/// A central equation: its LaTeX, without dollar signs, and what it says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equation {
    pub latex: String,
    pub meaning: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Term {
    pub term: String,
    pub definition: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Related {
    /// Citation key of a paper already in the library.
    pub key: String,
    pub relation: String,
    pub note: String,
}

/// A link between two papers in the library, as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub src: i64,
    pub dst: i64,
    pub relation: String,
    pub note: String,
}

/// A link seen from one paper: the other end and the direction.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkView {
    pub other_id: i64,
    pub other_key: String,
    pub other_title: String,
    pub other_doi: Option<String>,
    pub relation: String,
    pub note: String,
    /// True when this paper made the link (it `relation`s the other).
    pub outgoing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagCount {
    pub tag: String,
    pub count: usize,
}

/// How a relation reads from the other paper's side: "builds-on" seen from the paper built
/// on is "built on by".
pub fn relation_label(relation: &str, outgoing: bool) -> String {
    if outgoing {
        return relation.replace('-', " ");
    }
    match relation {
        "builds-on" => "built on by".into(),
        "extends" => "extended by".into(),
        "extended-by" => "extends".into(),
        "supports" => "supported by".into(),
        "contradicts" => "contradicted by".into(),
        "reviews" => "reviewed by".into(),
        "reviewed-by" => "reviews".into(),
        other => other.replace('-', " "),
    }
}

/// One entry of a paper's reference list (from Crossref).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    /// Lower-case DOI, when Crossref knows it.
    pub doi: Option<String>,
    /// The citation as printed, or as close as Crossref gives it.
    pub text: String,
    /// The library paper with this DOI, if any.
    pub in_library: Option<i64>,
}

/// A passage the person marked in the PDF.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Highlight {
    pub id: i64,
    pub paper_id: i64,
    /// Zero-based page index.
    pub page: usize,
    pub quote: String,
    pub comment: String,
    pub created_at: i64,
    /// The highlight's id on every device (the local `id` differs between them).
    pub uid: String,
}

/// An earlier reading of a paper, kept when it is read again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryVersion {
    pub id: i64,
    pub paper_id: i64,
    pub summary: Summary,
    pub created_at: i64,
}

/// A saved search for new papers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feed {
    pub id: i64,
    pub query: String,
    /// `arxiv`, `preprints` (bioRxiv/medRxiv via Europe PMC), `pubmed`.
    pub sources: Vec<String>,
    pub checked_at: Option<i64>,
    pub unseen: usize,
}

/// A paper a feed found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedItem {
    pub id: i64,
    pub feed_id: i64,
    /// What to add it by: a DOI or `arXiv:<id>`.
    pub ident: String,
    pub title: String,
    pub authors: String,
    pub date: String,
    pub source: String,
    #[serde(rename = "abstract")]
    pub abstract_: String,
    pub url: String,
    pub seen: bool,
    pub dismissed: bool,
    pub found_at: i64,
}
