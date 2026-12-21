//! A paper's figures as PNG images, with their captions and pages.
//!
//! Darkline finds most figures and their captions (as its reading mode does). A caption it found
//! without a figure — often a figure drawn as vector paths — gets the band of the page between it
//! and the text above it (or below, for a caption set above its figure). Each figure is rendered
//! from the page, so vector plots come out sharp, and saved in `figures/<key>/` with an index,
//! `figures.json`.

use anyhow::{Context, Result};
use reader_core::{CancelToken, Document, PixelRect, Rect, RenderRequest};
use reader_export::Block;
use reader_export::images::{PageImageFormat, encode_rgba};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Bumped when finding figures improves, so older indexes are made again.
pub const VERSION: u32 = 1;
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

/// "Figure 2 Effect of…" / "Fig. 2." → "Figure 2"; `None` for captions of tables and others.
pub fn label(caption: &str) -> Option<String> {
    let t = caption.trim_start_matches(['*', '_', ' ']);
    let rest = ["Figure", "FIGURE", "Fig.", "FIG.", "Fig", "FIG"].iter().find_map(|w| t.strip_prefix(w))?;
    let rest = rest.trim_start();
    let n: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if n.is_empty() || !n.chars().next().is_some_and(|c| c.is_ascii_digit() || c == 'S') {
        return None;
    }
    Some(format!("Figure {n}"))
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
}

/// The free band beside a caption: above it, from the text line nearest above it; else below
/// it, to the nearest line below. As wide as the text when the caption spans most of it (a
/// figure is often a little wider than its caption), else as the caption's column.
fn band(caption: Rect, lines: &[Rect], page_w: f32, page_h: f32) -> Option<Rect> {
    let left = lines.iter().map(|l| l.x0).fold(caption.x0, f32::min);
    let right = lines.iter().map(|l| l.x1).fold(caption.x1, f32::max);
    let (x0, x1) = if caption.x1 - caption.x0 > 0.6 * (right - left) { (left - 12.0, right + 12.0) } else { (caption.x0 - 6.0, caption.x1 + 6.0) };
    let (x0, x1) = (x0.max(0.0), x1.min(page_w));
    let side: Vec<&Rect> = lines.iter().filter(|l| overlaps_x(l, x0, x1)).collect();
    let above = side.iter().filter(|l| l.y1 <= caption.y0 + 1.0).map(|l| l.y1).fold(24.0f32, f32::max);
    if caption.y0 - above >= MIN_BAND {
        return Some(Rect { x0, y0: above + 3.0, x1, y1: caption.y0 - 3.0 });
    }
    let below = side.iter().filter(|l| l.y0 >= caption.y1 - 1.0).map(|l| l.y0).fold(page_h - 24.0, f32::min);
    (below - caption.y1 >= MIN_BAND).then_some(Rect { x0, y0: caption.y1 + 3.0, x1, y1: below - 3.0 })
}

/// The bounds of what isn't (near) white in an RGBA image, with a small margin.
fn content_bounds(w: u32, h: u32, rgba: &[u8]) -> Option<(u32, u32, u32, u32)> {
    let ink = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        rgba.get(i..i + 3).is_some_and(|p| p.iter().any(|&c| c < 235))
    };
    let rows: Vec<u32> = (0..h).filter(|&y| (0..w).any(|x| ink(x, y))).collect();
    let cols: Vec<u32> = (0..w).filter(|&x| (0..h).any(|y| ink(x, y))).collect();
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

fn plain(i: &reader_export::Inline) -> String {
    i.iter().map(|s| s.text.as_str()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every captioned figure of the document, in reading order.
fn find(doc: &Document, cancel: &CancelToken) -> Result<Vec<Found>> {
    let pass = reader_export::Pass::sample(doc, cancel).map_err(|e| anyhow::anyhow!("{e}"))?;
    let n = doc.page_count();
    let mut out = Vec::new();
    for w in (0..n).step_by(6) {
        let pages: Vec<usize> = (w..(w + 6).min(n)).collect();
        let flow = reader_export::flow(doc, &pages, &pass, cancel).map_err(|e| anyhow::anyhow!("{e}"))?;
        // Every text line on each page (not a figure's own labels), to find the band a figure takes.
        let mut lines: std::collections::HashMap<usize, Vec<Rect>> = std::collections::HashMap::new();
        for s in flow.blocks.iter().filter(|b| !matches!(b.block, Block::Figure { .. })).flat_map(|b| &b.source).chain(&flow.left_out) {
            lines.entry(s.page).or_default().push(s.rect);
        }
        // The figures since the last caption are its (a figure's halves share one).
        let mut waiting: Vec<(usize, Rect)> = Vec::new();
        for b in &flow.blocks {
            let caption = match &b.block {
                Block::Caption(t) => Some(plain(t)),
                // A caption set as a paragraph that opens with its label in bold ("Fig 1." in PLOS).
                Block::Para(t) if t.first().is_some_and(|s| s.bold) && label(&plain(t)).is_some() => Some(plain(t)),
                _ => None,
            };
            match (&b.block, b.region, caption) {
                (Block::Figure { .. }, Some((page, rect)), _) => waiting.push((page, rect)),
                (_, _, Some(caption)) => {
                    // The free band beside the caption, on its first page.
                    let free = b.source.first().and_then(|first| {
                        let page = first.page;
                        let cap = b.source.iter().filter(|s| s.page == page).fold(first.rect, |u, s| union(u, s.rect));
                        let own: Vec<Rect> = lines.get(&page).into_iter().flatten().copied().filter(|l| !b.source.iter().any(|s| s.rect == *l)).collect();
                        let size = doc.page_size(page).map(|s| (s.w, s.h)).unwrap_or((612.0, 792.0));
                        band(cap, &own, size.0, size.1).map(|r| (page, r))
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
                            out.push(Found { page, rect, caption: caption.clone() });
                        }
                    } else if label(&caption).is_some()
                        && let Some((page, rect)) = free
                    {
                        out.push(Found { page, rect, caption });
                    }
                }
                (Block::Page { .. }, _, _) => {}
                _ => waiting.clear(),
            }
        }
    }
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
        assert_eq!(label("Table 1 Methods"), None);
        assert_eq!(label("Figures were made with R"), None);
    }

    #[test]
    fn the_band_above_a_caption_is_found() {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        // DESeq2's page 3: only the running head above Figure 1's caption.
        let caption = r(63.0, 267.0, 533.0, 346.0);
        let lines = [r(57.0, 42.0, 195.0, 51.0), r(57.0, 376.0, 291.0, 410.0)];
        let b = band(caption, &lines, 595.0, 794.0).unwrap();
        assert!(b.y0 > 51.0 && b.y0 < 56.0 && b.y1 < 267.0);
        assert!(b.x0 < 57.0 && b.x1 > 539.0, "as wide as the text");
        // Text right above: a caption set above its figure takes the band below.
        let lines = [r(57.0, 240.0, 539.0, 262.0), r(57.0, 600.0, 539.0, 610.0)];
        let b = band(caption, &lines, 595.0, 794.0).unwrap();
        assert!(b.y0 > 346.0 && b.y1 < 600.0);
        // No room either side.
        assert!(band(caption, &[r(57.0, 250.0, 539.0, 262.0), r(57.0, 350.0, 539.0, 360.0)], 595.0, 794.0).is_none());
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
    }
}
