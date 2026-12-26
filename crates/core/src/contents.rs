//! What a PDF holds, to go straight to it: its sections and its tables.

use crate::extract::join_soft_hyphens;
use crate::figures::{flow, plain};
use anyhow::{Context, Result};
use reader_core::outline::{GenerateFrom, OutlineItem};
use reader_core::{CancelToken, Document};
use reader_export::{Block, FlowBlock};
use std::path::Path;

/// How deep sections are listed: a paper's sections, their parts, and the parts of those.
const DEPTH: usize = 3;
/// A PDF's own bookmarks with fewer places than this say too little ("Title page").
const FEW: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    /// 0 for a main section.
    pub depth: usize,
    /// Zero-based.
    pub page: usize,
    /// How far down the page it begins, in points, when that is known.
    pub top: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// "Table 2".
    pub label: String,
    pub caption: String,
    /// Zero-based.
    pub page: usize,
    pub top: f32,
    /// Its cells by row; one that a merged cell covers is empty.
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub sections: Vec<Section>,
    pub tables: Vec<Table>,
}

impl Contents {
    /// The section that the top of `page` is in, or the first to begin on it.
    pub fn at(&self, page: usize) -> Option<usize> {
        self.sections.iter().position(|s| s.page == page).or_else(|| self.sections.iter().rposition(|s| s.page < page))
    }
}

impl Table {
    pub fn columns(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }

    /// The caption without its label.
    pub fn about(&self) -> &str {
        self.caption.strip_prefix(&self.label).unwrap_or(&self.caption).trim_start_matches([' ', '.', ':', '|', '–', '—'])
    }

    /// The table as CSV (RFC 4180), every row as wide as the widest.
    pub fn csv(&self) -> String {
        let columns = self.columns();
        let mut out = String::new();
        for row in &self.rows {
            for i in 0..columns {
                if i > 0 {
                    out.push(',');
                }
                let cell = row.get(i).map_or("", String::as_str);
                if cell.contains([',', '"', '\n', '\r']) {
                    out.push('"');
                    out.push_str(&cell.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(cell);
                }
            }
            out.push_str("\r\n");
        }
        out
    }
}

/// Read a PDF's sections and tables. Takes about as long as reading its text.
pub fn read(pdf: &Path) -> Result<Contents> {
    let doc = Document::open(pdf).with_context(|| format!("opening {}", pdf.display()))?;
    let cancel = CancelToken::new();
    let mut sections = flatten(&doc.outline());
    if sections.len() < FEW {
        // One made from the headings; a PDF without any is still worth its tables.
        let made = doc.generate_outline(GenerateFrom::Auto, &cancel).map(|g| flatten(&g.items)).unwrap_or_default();
        if made.len() > sections.len() {
            sections = made;
        }
    }
    Ok(Contents { sections, tables: tables(&flow(&doc, &cancel)?.0) })
}

fn flatten(items: &[OutlineItem]) -> Vec<Section> {
    fn add(items: &[OutlineItem], depth: usize, out: &mut Vec<Section>) {
        for i in items {
            let title = join_soft_hyphens(&i.title).split_whitespace().collect::<Vec<_>>().join(" ");
            // Figures have a tab of their own.
            if let Some(page) = i.page.filter(|_| !title.is_empty() && crate::figures::label(&title).is_none()) {
                out.push(Section { title, depth, page, top: i.top });
            }
            if depth + 1 < DEPTH {
                add(&i.children, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    // Under the paper's title alone, the sections are its children.
    let items = match items {
        [title] if title.children.len() > 1 => &title.children,
        _ => items,
    };
    add(items, 0, &mut out);
    out
}

/// "Table 2 Primers used" → "Table 2", "Extended Data Table 1 | …" → "Extended Data Table 1";
/// `None` for what isn't a table's caption.
fn label(caption: &str) -> Option<String> {
    for kind in ["Extended Data ", "Supplementary ", "Supplemental "] {
        if let Some(rest) = caption.strip_prefix(kind) {
            return label(rest).map(|l| format!("{kind}{l}"));
        }
    }
    let rest = ["Table", "TABLE"].iter().find_map(|w| caption.strip_prefix(w))?;
    let n: String = rest.strip_prefix(' ')?.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let numbered = n.contains(|c: char| c.is_ascii_digit()) || (!n.is_empty() && n.chars().all(|c| "IVX".contains(c)));
    numbered.then(|| format!("Table {n}"))
}

/// The tables that have a caption, over or under them on their page. What else is set in columns
/// is mostly a figure's labels.
fn tables(blocks: &[FlowBlock]) -> Vec<Table> {
    let caption = |b: &FlowBlock| match &b.block {
        Block::Caption(t) | Block::Para(t) | Block::Heading { text: t, .. } => Some(plain(t)).and_then(|t| Some((label(&t)?, t))),
        _ => None,
    };
    let page = |b: &FlowBlock| b.source.first().map(|s| s.page).or(b.region.map(|r| r.0));
    let top = |b: &FlowBlock| b.source.iter().map(|s| s.rect.y0).fold(f32::INFINITY, f32::min);
    let mut used = vec![false; blocks.len()];
    let mut out = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let Block::Table { rows, .. } = &b.block else { continue };
        let Some(p) = page(b) else { continue };
        // The nearest caption, those before it first.
        let near = (i.saturating_sub(3)..i).rev().chain(i + 1..(i + 4).min(blocks.len()));
        let Some((at, (label, caption))) = near.filter(|&j| !used[j] && page(&blocks[j]) == Some(p)).find_map(|j| Some((j, caption(&blocks[j])?))) else { continue };
        used[at] = true;
        let clean = |c: &String| join_soft_hyphens(c).split_whitespace().collect::<Vec<_>>().join(" ");
        let top = top(b).min(top(&blocks[at]));
        out.push(Table { label, caption, page: p, top: if top.is_finite() { top } else { 0.0 }, rows: rows.iter().map(|r| r.iter().map(clean).collect()).collect() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, page: usize, children: Vec<OutlineItem>) -> OutlineItem {
        OutlineItem { title: title.into(), page: Some(page), children, ..Default::default() }
    }

    #[test]
    fn sections_are_listed_without_the_papers_title_or_its_figures() {
        let paper = item("A paper", 0, vec![item("Results", 1, vec![item("A  find\u{ad} ing", 2, vec![])]), item("Fig. 1 A plot", 1, vec![]), item("Methods", 4, vec![])]);
        let sections = flatten(&[paper]);
        assert_eq!(sections.iter().map(|s| (s.title.as_str(), s.depth, s.page)).collect::<Vec<_>>(), [("Results", 0, 1), ("A finding", 1, 2), ("Methods", 0, 4)]);
        let c = Contents { sections, tables: vec![] };
        assert_eq!([0, 1, 2, 3, 4, 9].map(|p| c.at(p)), [None, Some(0), Some(1), Some(1), Some(2), Some(2)]);
    }

    #[test]
    fn table_captions_are_labelled() {
        for (caption, is) in [("Table 1: Maximum path lengths", Some("Table 1")), ("TABLE IV Results", Some("Table IV")), ("Extended Data Table 2 | Cohorts", Some("Extended Data Table 2")), ("Table S3. Primers", Some("Table S3")), ("Tables were made by hand", None), ("Table of contents", None)] {
            assert_eq!(label(caption).as_deref(), is, "{caption}");
        }
    }

    #[test]
    fn a_table_becomes_csv() {
        let rows = [vec!["Model", "BLEU, \"dev\""], vec!["base"], vec!["", "25.8"]].iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect();
        let t = Table { label: "Table 1".into(), caption: String::new(), page: 0, top: 0.0, rows };
        assert_eq!(t.csv(), "Model,\"BLEU, \"\"dev\"\"\"\r\nbase,\r\n,25.8\r\n");
    }
}
