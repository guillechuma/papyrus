//! A PDF's text as Markdown, through Darkline's export pipeline (headings, paragraphs,
//! lists, tables), plus what its metadata and first pages say about it.

use anyhow::{Context, Result};
use reader_core::{CancelToken, Document};
use std::path::Path;

pub struct Extracted {
    pub markdown: String,
    pub pages: usize,
    pub title: Option<String>,
    pub author: Option<String>,
    /// A DOI printed on the first pages (or in the metadata).
    pub doi: Option<String>,
}

pub fn pdf_to_markdown(path: &Path) -> Result<Extracted> {
    let doc = Document::open(path).with_context(|| format!("opening {}", path.display()))?;
    let pages: Vec<usize> = (0..doc.page_count()).collect();
    let opts = reader_export::Options { page_markers: true, ..reader_export::Options::default() };
    let mut bytes = Vec::new();
    reader_export::export(&doc, &pages, &opts, None, &CancelToken::new(), &mut bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
    let markdown = String::from_utf8_lossy(&bytes).into_owned();
    let info = doc.info();
    let head: String = markdown.chars().take(20_000).collect();
    let doi = [info.subject.as_deref(), info.keywords.as_deref(), Some(head.as_str())].into_iter().flatten().find_map(crate::fetch::find_doi);
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| s.len() > 3 && !s.to_ascii_lowercase().starts_with("microsoft word"));
    Ok(Extracted { markdown, pages: pages.len(), title: clean(info.title), author: clean(info.author), doi })
}

/// The DOI a PDF gives on its first pages or in its metadata, read quickly.
pub fn pdf_doi(path: &Path) -> Option<String> {
    let doc = Document::open(path).ok()?;
    let pages: Vec<usize> = (0..doc.page_count().min(2)).collect();
    let mut bytes = Vec::new();
    reader_export::export(&doc, &pages, &reader_export::Options::default(), None, &CancelToken::new(), &mut bytes).ok()?;
    let head = String::from_utf8_lossy(&bytes);
    let info = doc.info();
    [info.subject.as_deref(), info.keywords.as_deref(), Some(head.as_ref())].into_iter().flatten().find_map(crate::fetch::find_doi)
}

/// Text with enough words to be worth summarizing (scans without a text layer have none).
pub fn has_text(md: &str) -> bool {
    md.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).take(300).count() >= 300
}
