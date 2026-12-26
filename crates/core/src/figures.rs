//! A paper's figures as PNG images, with their captions and pages.
//!
//! Darkline finds most figures and their captions (as its reading mode does). A caption it found
//! without a figure — often a figure drawn as vector paths — gets the band of the page between it
//! and the text above it (or below, for a caption set above its figure). Each figure is rendered
//! from the page, so vector plots come out sharp. The labels of a vector figure are text on the page
//! like any other: only what reads as the paper's own text (see [`Text`]) ends a band. Saved in `figures/<key>/` with an index,
//! `figures.json`.

use anyhow::{Context, Result};
use reader_core::{CancelToken, Document, PixelRect, Rect, RenderRequest};
use reader_export::Block;
use reader_export::images::{PageImageFormat, encode_rgba};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Bumped when finding figures improves, so older indexes are made again.
pub const VERSION: u32 = 3;
/// Rendering resolution: sharp on a Retina screen at the width the app shows them.
const DPI: f32 = 200.0;
/// A band thinner than this (points) holds no figure.
const MIN_BAND: f32 = 40.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    /// "Figure 3", or "Figure" when the caption doesn't number it.
    pub label: String,
    /// 1-based, as page references are.
    pub page: u32,
    /// The image's file name in the paper's figures folder.
    pub file: String,
    pub caption: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Index {
    pub version: u32,
    pub figures: Vec<Figure>,
}

/// "Figure 2 Effect of…" / "Fig. 2." → "Figure 2", "Extended Data Fig. 1" → "Extended Data Figure
/// 1"; `None` for captions of tables and others.
pub fn label(caption: &str) -> Option<String> {
    let t = caption.trim_start_matches(['*', '_', ' ']);
    if let Some((kind, rest)) = ["Extended Data", "Supplementary"].iter().find_map(|k| Some((k, t.strip_prefix(k)?))) {
        return label(rest).map(|l| format!("{kind} {l}"));
    }
    let rest = ["Figure", "FIGURE", "Fig.", "FIG.", "Fig", "FIG"].iter().find_map(|w| t.strip_prefix(w))?;
    let rest = rest.trim_start();
    let n: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if n.is_empty() || !n.chars().next().is_some_and(|c| c.is_ascii_digit() || c == 'S') {
        return None;
    }
    Some(format!("Figure {n}"))
}

/// Whether a caption's label ends in a bar, as Nature's do; no sentence of the text opens so.
fn barred(caption: &str) -> bool {
    caption.split_once('|').is_some_and(|(before, _)| before.split_whitespace().count() <= 4 && before.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == ' '))
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }
}

fn overlaps_x(a: &Rect, x0: f32, x1: f32) -> bool {
    a.x1 > x0 + 2.0 && a.x0 < x1 - 2.0
}

/// One figure found on a page: its region and caption.
struct Found {
    page: usize,
    rect: Rect,
    caption: String,
    /// Nothing but its place under the caption says it is the caption's.
    guessed_below: bool,
}

/// Leave out what a caption took from under it that is another's: a caption alone on the page
/// after its figure would show the next figure as its own.
fn drop_taken(found: &mut Vec<Found>) {
    let area = |r: &Rect| (r.x1 - r.x0).max(0.0) * (r.y1 - r.y0).max(0.0);
    let taken: Vec<bool> = (0..found.len())
        .map(|i| {
            let f = &found[i];
            f.guessed_below
                && found.iter().enumerate().any(|(j, o)| {
                    let both = Rect { x0: f.rect.x0.max(o.rect.x0), y0: f.rect.y0.max(o.rect.y0), x1: f.rect.x1.min(o.rect.x1), y1: f.rect.y1.min(o.rect.y1) };
                    j != i && o.page == f.page && !o.guessed_below && area(&both) > 0.5 * area(&f.rect)
                })
        })
        .collect();
    let mut taken = taken.into_iter();
    found.retain(|_| !taken.next().unwrap_or(false));
}

/// What is written on a page that a figure doesn't reach over.
#[derive(Default)]
struct Text {
    /// Lines of the paper's own text, its headings, captions and tables, and running heads.
    lines: Vec<Rect>,
    /// The figures' captions.
    captions: Vec<Rect>,
}

/// The height of a line of the paper's text: the one most of its paragraphs' width is set in.
fn body_height(blocks: &[reader_export::FlowBlock]) -> f32 {
    let mut widths: std::collections::HashMap<u32, f32> = std::collections::HashMap::new();
    for b in blocks.iter().filter(|b| matches!(b.block, Block::Para(_)) && b.source.len() >= 3) {
        for s in &b.source {
            *widths.entry(((s.rect.y1 - s.rect.y0) * 2.0).round() as u32).or_default() += s.rect.x1 - s.rect.x0;
        }
    }
    widths.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(9.0, |(h, _)| h as f32 / 2.0)
}

/// Whether a paragraph is the paper's text rather than a figure's label: set about as large, in
/// lines about as wide as a column.
fn is_text(lines: &[Rect], body: f32, page_w: f32) -> bool {
    let mut heights: Vec<f32> = lines.iter().map(|l| l.y1 - l.y0).collect();
    heights.sort_by(f32::total_cmp);
    let widest = lines.iter().map(|l| l.x1 - l.x0).fold(0.0, f32::max);
    heights.get(heights.len() / 2).is_some_and(|h| *h >= 0.85 * body) && widest >= 0.25 * page_w
}

/// The running heads and feet among the lines the text left out, which may also be a figure's
/// labels: a head is the first line of its page, at the same height as another page's.
fn heads_and_feet(left_out: &[(usize, Rect)], page_h: impl Fn(usize) -> f32) -> Vec<(usize, Rect)> {
    let mut first: std::collections::HashMap<usize, f32> = std::collections::HashMap::new();
    for (page, r) in left_out.iter().filter(|(_, r)| r.y0.is_finite()) {
        first.entry(*page).and_modify(|y| *y = y.min(r.y0)).or_insert(r.y0);
    }
    let head = |page: usize, r: &Rect| {
        let top = first[&page];
        r.y1 < 0.1 * page_h(page) && r.y0 <= top + 4.0 && first.iter().any(|(p, y)| *p != page && (y - top).abs() < 2.0)
    };
    left_out.iter().filter(|(p, r)| r.y0.is_finite() && (r.y0 > 0.9 * page_h(*p) || head(*p, r))).copied().collect()
}

/// The free band beside a caption: above it, from the text nearest above it; else below it, to
/// the nearest text below. A figure is often wider than its caption, which may be set in one
/// column, or in two under it: the band is as wide as the page's text when nothing but the figure
/// is there, else as the caption's column.
fn band(caption: Rect, text: &Text, page_w: f32, page_h: f32) -> Option<Rect> {
    let left = text.lines.iter().map(|l| l.x0).fold(caption.x0, f32::min);
    let right = text.lines.iter().map(|l| l.x1).fold(caption.x1, f32::max);
    let wide = ((left - 12.0).max(0.0), (right + 12.0).min(page_w));
    let column = ((caption.x0 - 6.0).max(0.0), (caption.x1 + 6.0).min(page_w));
    let spans = caption.x1 - caption.x0 > 0.6 * (right - left);
    let above = |(x0, x1): (f32, f32)| text.lines.iter().filter(|l| overlaps_x(l, x0, x1) && l.y1 <= caption.y0 + 1.0).map(|l| l.y1).fold(24.0f32, f32::max);
    let below = |(x0, x1): (f32, f32)| text.lines.iter().filter(|l| overlaps_x(l, x0, x1) && l.y0 >= caption.y1 - 1.0).map(|l| l.y0).fold(page_h - 24.0, f32::min);
    // Another figure beside this one, with its own caption.
    let beside = |y0: f32, y1: f32| text.captions.iter().any(|c| !overlaps_x(c, column.0, column.1) && c.y1 > y0 && c.y0 < y1);
    let top = above(if spans { wide } else { column });
    if caption.y0 - top >= MIN_BAND {
        let (x0, x1) = if spans || (above(wide) <= top + 6.0 && !beside(top, caption.y1 + MIN_BAND)) { wide } else { column };
        return Some(Rect { x0, y0: top.max(above((x0, x1))) + 3.0, x1, y1: caption.y0 - 3.0 });
    }
    let (x0, x1) = if spans { wide } else { column };
    let end = below((x0, x1));
    (end - caption.y1 >= MIN_BAND).then_some(Rect { x0, y0: caption.y1 + 3.0, x1, y1: end - 3.0 })
}

/// The bounds of what isn't (near) white in an RGBA image, with a small margin.
fn content_bounds(w: u32, h: u32, rgba: &[u8]) -> Option<(u32, u32, u32, u32)> {
    let ink = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        rgba.get(i..i + 3).is_some_and(|p| p.iter().any(|&c| c < 235))
    };
    let mut rows: Vec<u32> = (0..h).filter(|&y| (0..w).any(|x| ink(x, y))).collect();
    // The rule under a running head, or over a caption, is not the figure's: a thin line alone,
    // across the page. A frame's edge has its sides next to it.
    let across = |y: u32| (0..w).filter(|&x| ink(x, y)).count() as u32 * 10 >= w * 8;
    let rule = |rows: &mut dyn Iterator<Item = u32>| -> usize {
        let rows: Vec<u32> = rows.take(16).collect();
        match rows.windows(2).position(|p| p[0].abs_diff(p[1]) > 8) {
            Some(i) if i < 6 && rows[..=i].iter().any(|&y| across(y)) => i + 1,
            _ => 0,
        }
    };
    let n = rule(&mut rows.iter().copied());
    rows.drain(..n);
    let n = rule(&mut rows.iter().rev().copied());
    rows.truncate(rows.len() - n);
    let cols: Vec<u32> = (0..w).filter(|&x| (*rows.first().unwrap_or(&0)..=*rows.last().unwrap_or(&0)).any(|y| ink(x, y))).collect();
    let (y0, y1, x0, x1) = (*rows.first()?, *rows.last()?, *cols.first()?, *cols.last()?);
    let m = 10;
    Some((x0.saturating_sub(m), y0.saturating_sub(m), (x1 + m + 1).min(w), (y1 + m + 1).min(h)))
}

/// A page region rendered, its blank margins trimmed, as PNG.
fn render(doc: &Document, page: usize, r: Rect, cancel: &CancelToken) -> Option<(Vec<u8>, u32, u32)> {
    let scale = DPI / 72.0;
    let px = PixelRect::new((r.x0 * scale).floor() as u32, (r.y0 * scale).floor() as u32, ((r.x1 - r.x0) * scale).ceil() as u32, ((r.y1 - r.y0) * scale).ceil() as u32);
    let bm = doc.render(&RenderRequest::page(page, scale).region(px), cancel).ok()?;
    let (x0, y0, x1, y1) = content_bounds(bm.width, bm.height, &bm.data)?;
    let (w, h) = (x1 - x0, y1 - y0);
    if w < 40 || h < 40 {
        return None;
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y1 {
        let i = ((y * bm.width + x0) * 4) as usize;
        out.extend_from_slice(&bm.data[i..i + (w * 4) as usize]);
    }
    let png = encode_rgba(w, h, &out, PageImageFormat::Png, 90).ok()?;
    Some((png, w, h))
}

/// A whole page as RGBA, `width` pixels wide: (width, height, pixels). For previews.
pub fn page_rgba(pdf: &Path, page: usize, width: u32) -> Result<(u32, u32, Vec<u8>)> {
    let doc = Document::open(pdf).map_err(|e| anyhow::anyhow!("{e}"))?;
    let w = doc.page_size(page).map(|s| s.w).unwrap_or(612.0);
    let scale = width as f32 / w;
    let bm = doc.render(&RenderRequest::page(page, scale), &CancelToken::new()).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok((bm.width, bm.height, bm.data))
}

pub(crate) fn plain(i: &reader_export::Inline) -> String {
    crate::extract::join_soft_hyphens(&i.iter().map(|s| s.text.as_str()).collect::<String>()).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a block says as a figure's or table's caption.
fn caption_of(b: &Block) -> Option<String> {
    match b {
        Block::Caption(t) => Some(plain(t)),
        // A caption set as a paragraph that opens with its label in bold ("Fig 1." in PLOS), or
        // with a bar after it ("Figure 1 | Coverage of…" in Nature).
        Block::Para(t) => Some(plain(t)).filter(|p| label(p).is_some() && (t.first().is_some_and(|s| s.bold) || barred(p))),
        _ => None,
    }
}

/// The document's blocks in reading order, and the text left out of them.
pub(crate) fn flow(doc: &Document, cancel: &CancelToken) -> Result<(Vec<reader_export::FlowBlock>, Vec<reader_export::Source>)> {
    let pass = reader_export::Pass::sample(doc, cancel).map_err(|e| anyhow::anyhow!("{e}"))?;
    let n = doc.page_count();
    let mut blocks = Vec::new();
    let mut left_out = Vec::new();
    for w in (0..n).step_by(6) {
        let pages: Vec<usize> = (w..(w + 6).min(n)).collect();
        let flow = reader_export::flow(doc, &pages, &pass, cancel).map_err(|e| anyhow::anyhow!("{e}"))?;
        blocks.extend(flow.blocks);
        left_out.extend(flow.left_out);
    }
    Ok((blocks, left_out))
}

/// Every captioned figure of the document, in reading order.
fn find(doc: &Document, cancel: &CancelToken) -> Result<Vec<Found>> {
    let (blocks, left_out) = flow(doc, cancel)?;
    let size = |page: usize| doc.page_size(page).map(|s| (s.w, s.h)).unwrap_or((612.0, 792.0));
    let body = body_height(&blocks);
    let mut texts: std::collections::HashMap<usize, Text> = std::collections::HashMap::new();
    let around = heads_and_feet(&left_out.iter().map(|s| (s.page, s.rect)).collect::<Vec<_>>(), |p| size(p).1);
    for (page, r) in &around {
        texts.entry(*page).or_default().lines.push(*r);
    }
    // A head may be taken for text on one page: it is where the other pages have theirs.
    let is_head = |page: usize, r: &Rect| r.y1 < 0.1 * size(page).1 && around.iter().any(|(_, h)| (h.y0 - r.y0).abs() < 2.0 && (h.x0 - r.x0).abs().min((h.x1 - r.x1).abs()) < 2.0);
    // The pages with a table that says it is one: what else looks like a table is a figure's part.
    let tables: std::collections::HashSet<usize> =
        blocks.iter().filter(|b| matches!(&b.block, Block::Caption(t) | Block::Para(t) if plain(t).to_lowercase().starts_with("table"))).flat_map(|b| b.source.first().map(|s| s.page)).collect();
    for b in &blocks {
        let caption = caption_of(&b.block);
        let of_figure = caption.as_deref().and_then(label).is_some();
        let mut by_page: std::collections::BTreeMap<usize, Vec<Rect>> = std::collections::BTreeMap::new();
        b.source.iter().for_each(|s| by_page.entry(s.page).or_default().push(s.rect));
        for (page, lines) in by_page {
            let ours = match &b.block {
                Block::Figure { .. } | Block::Page { .. } => false,
                Block::Heading { .. } => true,
                Block::Table { .. } => tables.contains(&page),
                _ => caption.is_some() || is_text(&lines, body, size(page).0),
            };
            let heads: Vec<Rect> = lines.iter().filter(|l| is_head(page, l)).copied().collect();
            if ours {
                let t = texts.entry(page).or_default();
                if of_figure {
                    t.captions.extend(lines.iter().copied().reduce(union));
                }
                t.lines.extend(lines);
            } else if !heads.is_empty() {
                texts.entry(page).or_default().lines.extend(heads);
            }
        }
    }

    let mut out: Vec<Found> = Vec::new();
    // The figures since the last caption are its (a figure's halves share one).
    let mut waiting: Vec<(usize, Rect)> = Vec::new();
    for b in &blocks {
        match (&b.block, b.region, caption_of(&b.block)) {
            (Block::Figure { .. }, Some((page, rect)), _) => waiting.push((page, rect)),
            (_, _, Some(caption)) => {
                let label = label(&caption);
                // "See next page for caption": here it is.
                if let Some(f) = out.last_mut().filter(|f| label.is_some() && self::label(&f.caption) == label && f.caption.to_lowercase().contains("next page for caption")) {
                    f.caption = caption;
                    waiting.clear();
                    continue;
                }
                // The free band beside the caption, on its first page.
                let free = b.source.first().and_then(|first| {
                    let page = first.page;
                    let cap = b.source.iter().filter(|s| s.page == page).fold(first.rect, |u, s| union(u, s.rect));
                    let (w, h) = size(page);
                    let all = texts.get(&page)?;
                    let not_own = |v: &[Rect]| v.iter().copied().filter(|l| *l != cap && !b.source.iter().any(|s| s.rect == *l)).collect();
                    band(cap, &Text { lines: not_own(&all.lines), captions: not_own(&all.captions) }, w, h).map(|r| (page, r))
                });
                if !waiting.is_empty() {
                    // One image per page for the caption's figures, taking the whole free band
                    // around them (a figure of several parts is often found in part).
                    let mut by_page: Vec<(usize, Rect)> = Vec::new();
                    for (page, r) in waiting.drain(..) {
                        match by_page.iter_mut().find(|(p, _)| *p == page) {
                            Some((_, u)) => *u = union(*u, r),
                            None => by_page.push((page, r)),
                        }
                    }
                    for (page, r) in by_page {
                        let (cx, cy) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
                        let rect = match free {
                            Some((fp, f)) if fp == page && (f.x0..f.x1).contains(&cx) && (f.y0..f.y1).contains(&cy) => union(r, f),
                            _ => r,
                        };
                        out.push(Found { page, rect, caption: caption.clone(), guessed_below: false });
                    }
                } else if label.is_some()
                    && let Some((page, rect)) = free
                {
                    let guessed_below = b.source.iter().filter(|s| s.page == page).all(|s| s.rect.y1 <= rect.y0);
                    out.push(Found { page, rect, caption, guessed_below });
                }
            }
            (Block::Page { .. }, _, _) => {}
            _ => waiting.clear(),
        }
    }
    drop_taken(&mut out);
    Ok(out)
}

/// Find the PDF's figures and save them as PNGs in `dir` (emptied first), with their index.
pub fn extract(pdf: &Path, dir: &Path) -> Result<Vec<Figure>> {
    let doc = Document::open(pdf).with_context(|| format!("opening {}", pdf.display()))?;
    let cancel = CancelToken::new();
    let found = find(&doc, &cancel)?;
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let mut figures = Vec::new();
    for (i, f) in found.iter().enumerate() {
        let Some((png, width, height)) = render(&doc, f.page, f.rect, &cancel) else { continue };
        let file = format!("fig{}.png", i + 1);
        std::fs::write(dir.join(&file), png)?;
        figures.push(Figure { label: label(&f.caption).unwrap_or_else(|| "Figure".into()), page: f.page as u32 + 1, file, caption: f.caption.clone(), width, height });
    }
    let index = Index { version: VERSION, figures: figures.clone() };
    std::fs::write(dir.join("figures.json"), serde_json::to_string_pretty(&index)?)?;
    Ok(figures)
}

/// The figures saved in `dir`, if they were found by this version.
pub fn load(dir: &Path) -> Option<Vec<Figure>> {
    let index: Index = serde_json::from_str(&std::fs::read_to_string(dir.join("figures.json")).ok()?).ok()?;
    (index.version == VERSION).then_some(index.figures)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_are_labelled() {
        assert_eq!(label("Figure 2 Effect of shrinkage").as_deref(), Some("Figure 2"));
        assert_eq!(label("Fig. 3. Stability").as_deref(), Some("Figure 3"));
        assert_eq!(label("FIGURE S4 More").as_deref(), Some("Figure S4"));
        assert_eq!(label("Extended Data Fig. 1 | Performance").as_deref(), Some("Extended Data Figure 1"));
        assert_eq!(label("Table 1 Methods"), None);
        assert_eq!(label("Figures were made with R"), None);
    }

    #[test]
    fn a_bar_after_the_label_makes_a_caption() {
        for yes in ["Figure 1 | Coverage of the gut", "Fig. 4 | Phylogenetic distribution", "Extended Data Fig. 1 | Performance"] {
            assert!(barred(yes) && label(yes).is_some(), "{yes}");
        }
        for no in ["Figure 1 shows the coverage", "Figure 2 gives P(a | b) for each", "Fig. 3b, the values |x| fall"] {
            assert!(!barred(no), "{no}");
        }
    }

    #[test]
    fn a_caption_does_not_take_the_next_figure() {
        let r = |y0, y1| Rect { x0: 40.0, y0, x1: 555.0, y1 };
        let f = |page, rect, caption: &str, guessed_below| Found { page, rect, caption: caption.into(), guessed_below };
        // Nature Communications: Figure 4's caption is on the page after it, over Figure 5.
        let mut found = vec![f(9, r(165.0, 470.0), "Fig. 4 |", true), f(9, r(165.0, 470.0), "Fig. 5 |", false), f(10, r(165.0, 470.0), "Fig. 6 |", true)];
        drop_taken(&mut found);
        assert_eq!(found.iter().map(|f| f.caption.as_str()).collect::<Vec<_>>(), ["Fig. 5 |", "Fig. 6 |"]);
    }

    #[test]
    fn the_band_above_a_caption_is_found() {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        // DESeq2's page 3: only the running head above Figure 1's caption.
        let caption = r(63.0, 267.0, 533.0, 346.0);
        let text = |lines: &[Rect]| Text { lines: lines.to_vec(), captions: Vec::new() };
        let lines = [r(57.0, 42.0, 195.0, 51.0), r(57.0, 376.0, 291.0, 410.0)];
        let b = band(caption, &text(&lines), 595.0, 794.0).unwrap();
        assert!(b.y0 > 51.0 && b.y0 < 56.0 && b.y1 < 267.0);
        assert!(b.x0 < 57.0 && b.x1 > 539.0, "as wide as the text");
        // Text right above: a caption set above its figure takes the band below.
        let lines = [r(57.0, 240.0, 539.0, 262.0), r(57.0, 600.0, 539.0, 610.0)];
        let b = band(caption, &text(&lines), 595.0, 794.0).unwrap();
        assert!(b.y0 > 346.0 && b.y1 < 600.0);
        // No room either side.
        assert!(band(caption, &text(&[r(57.0, 250.0, 539.0, 262.0), r(57.0, 350.0, 539.0, 360.0)]), 595.0, 794.0).is_none());
    }

    #[test]
    fn a_figure_may_be_wider_than_its_caption() {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        // Nature: the caption starts in the left column, under a figure as wide as the page.
        let caption = r(40.0, 640.0, 289.0, 700.0);
        let head = r(40.0, 30.0, 555.0, 40.0);
        let text = |more: &[Rect], captions: &[Rect]| Text { lines: [&[head], more, captions].concat(), captions: captions.to_vec() };
        let b = band(caption, &text(&[r(306.0, 640.0, 555.0, 700.0)], &[]), 595.0, 794.0).unwrap();
        assert!(b.x1 > 555.0 && b.y0 < 50.0);
        // Text in the other column: the figure keeps to its own.
        let b = band(caption, &text(&[r(306.0, 100.0, 555.0, 600.0)], &[]), 595.0, 794.0).unwrap();
        assert!(b.x1 < 300.0 && b.y0 < 50.0);
        // Another figure there, with its caption.
        let b = band(caption, &text(&[], &[r(306.0, 650.0, 555.0, 690.0)]), 595.0, 794.0).unwrap();
        assert!(b.x1 < 300.0);
    }

    #[test]
    fn panel_letters_are_not_a_running_head() {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        let (head, a, foot) = (r(40.0, 23.0, 84.0, 34.0), r(40.0, 51.0, 46.0, 61.0), r(40.0, 763.0, 130.0, 772.0));
        // Set a little lower than the head's line, by its size.
        let link = r(395.0, 25.0, 561.0, 33.0);
        let found = heads_and_feet(&[(2, head), (2, link), (2, a), (4, a), (4, head), (4, foot), (5, a)], |_| 794.0);
        assert_eq!(found, [(2, head), (2, link), (4, head), (4, foot)]);
    }

    #[test]
    fn a_figures_labels_are_not_text() {
        let line = |w: f32, h: f32| Rect { x0: 40.0, y0: 0.0, x1: 40.0 + w, y1: h };
        assert!(is_text(&[line(240.0, 9.0), line(80.0, 9.0)], 9.0, 595.0));
        assert!(!is_text(&[line(220.0, 7.0)], 9.0, 595.0), "an axis title");
        assert!(!is_text(&[line(40.0, 9.0)], 9.0, 595.0), "a tick's number");
    }

    #[test]
    fn blank_margins_are_trimmed() {
        // 100×60 white with ink at (30..50, 20..40).
        let (w, h) = (100u32, 60u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 20..40 {
            for x in 30..50 {
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        assert_eq!(content_bounds(w, h, &px), Some((20, 10, 60, 50)));
        assert_eq!(content_bounds(w, h, &vec![255u8; (w * h * 4) as usize]), None);
        // With the rule under a running head above it.
        for x in 0..w {
            px[(((2 * w) + x) * 4) as usize] = 0;
        }
        assert_eq!(content_bounds(w, h, &px), Some((20, 10, 60, 50)));
    }
}
