//! What a link inside a PDF leads to, as a small picture: the reference it cites, or the figure,
//! table or section it names.

use crate::figures::Figure;
use reader_core::text::TextPage;
use reader_core::{CancelToken, Document, PixelRect, Rect, RenderRequest};

/// How far from the place a link names, in points, the line it means may begin.
const NEAR: f32 = 16.0;
/// The most of a page that is shown under a line found, and under a place where none was.
const ENTRY: f32 = 110.0;
const PLACE: f32 = 250.0;
/// White around the text.
const MARGIN: f32 = 6.0;

/// A part of a page, as RGBA.
pub struct Excerpt {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// How wide that part is on the page, in points.
    pub points: f32,
}

/// A link from one place in a PDF to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    /// The page it is on (zero-based), and where on it.
    pub from: usize,
    pub rect: [f32; 4],
    /// The page it leads to, and how far down that when it says.
    pub page: usize,
    pub top: Option<f32>,
}

/// The figure that a link names, of those found in the PDF: "Fig. 2a", or the "2a" of one.
pub fn figure<'a>(doc: &Document, link: &Link, figures: &'a [Figure]) -> Option<&'a Figure> {
    let source = doc.text_page(link.from).ok()?;
    let (says, before) = said(&source, link.rect);
    let word = |t: &str| t.trim_end_matches(|c: char| !c.is_alphabetic()).rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or_default().to_lowercase();
    let names = |w: &str| matches!(w, "fig" | "figs" | "figure" | "figures");
    let first = mark(&says);
    let (named, number) = if names(&first.to_lowercase()) { (true, number(&says)?) } else { (names(&word(&before)), number(&first)?) };
    let label = format!("Figure {number}");
    // "Figs. 1a and 2b": the second says so only where it leads.
    let leads = || {
        let there = doc.text_page(link.page).ok()?;
        there.lines.iter().any(|l| link.top.is_some_and(|t| (l.bbox.y0 - t).abs() < NEAR) && crate::figures::label(&there.text_range(l.chars.clone())).as_ref() == Some(&label)).then_some(())
    };
    if !named {
        leads()?;
    }
    figures.iter().find(|f| f.label == label)
}

/// The first whole number in `t`.
fn number(t: &str) -> Option<String> {
    let n: String = t.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    (!n.is_empty()).then_some(n)
}

/// Draw where a link leads, `px` pixels wide.
pub fn excerpt(doc: &Document, link: &Link, px: u32) -> Option<Excerpt> {
    let Link { from, rect, page, top } = *link;
    let size = doc.page_size(page).ok()?;
    let whole = |top: f32| Rect::new(0.0, top, size.w, (top + PLACE).min(size.h));
    let r = match top.filter(|t| t.is_finite()) {
        // Near the foot of a page, its last part.
        Some(t) => {
            let says = doc.text_page(from).map(|p| said(&p, rect).0).unwrap_or_default();
            doc.text_page(page).ok().and_then(|p| entry(&p, &says, t)).unwrap_or_else(|| whole((t - MARGIN).clamp(0.0, (size.h - PLACE).max(0.0))))
        }
        None => whole(0.0),
    };
    let r = Rect::new(r.x0.max(0.0), r.y0.max(0.0), r.x1.min(size.w), r.y1.min(size.h));
    if r.width() < 1.0 || r.height() < 1.0 {
        return None;
    }
    // A page of an absurd size stays a picture of a sane one.
    let scale = (px as f32 / r.width()).min(8.0).min(px as f32 * 2.0 / r.height());
    let region = PixelRect::new((r.x0 * scale) as u32, (r.y0 * scale) as u32, (r.width() * scale).ceil() as u32, (r.height() * scale).ceil() as u32);
    let bm = doc.render(&RenderRequest::page(page, scale).region(region), &CancelToken::new()).ok()?;
    Some(Excerpt { width: bm.width, height: bm.height, rgba: bm.data, points: r.width() })
}

/// The words under a link, and the few before it.
fn said(page: &TextPage, [x0, y0, x1, y1]: [f32; 4]) -> (String, String) {
    let inside = |r: Rect| {
        let (x, y) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
        x >= x0 && x <= x1 && y >= y0 && y <= y1
    };
    let under: Vec<usize> = (0..page.chars.len()).filter(|&i| inside(page.chars[i].quad.bbox())).collect();
    let Some(&first) = under.first() else { return Default::default() };
    (under.iter().map(|&i| page.chars[i].c).collect(), page.text_range(first.saturating_sub(12)..first))
}

/// What tells a reference from the next: its number, or its first author's name.
fn mark(says: &str) -> String {
    let says = says.trim_start_matches(|c: char| !c.is_alphanumeric());
    let digits = says.starts_with(|c: char| c.is_ascii_digit());
    says.chars().take_while(|c| if digits { c.is_ascii_digit() } else { c.is_alphanumeric() }).collect()
}

/// The entry at `top` that is what the link says, in its own column.
fn entry(page: &TextPage, says: &str, top: f32) -> Option<Rect> {
    let says = mark(says);
    // These name a place on the page, more than a line of it.
    if says.is_empty() || ["fig", "figs", "figure", "figures", "table", "tables"].contains(&says.to_lowercase().as_str()) {
        return None;
    }
    let lines: Vec<Line> = page.lines.iter().map(|l| (l.bbox, page.text_range(l.chars.clone()))).collect();
    let far = |l: &Line| (l.0.y0 - top).abs();
    let mut near: Vec<&Line> = lines.iter().filter(|l| far(l) <= NEAR).collect();
    near.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let found = near.iter().find(|l| mark(&l.1) == says).map(|l| upto_next(&lines, l, &says).0).or_else(|| {
        // "(Li, 2009)" can be two links, one of them the year: the entry there with that year.
        let year = says.len() == 4 && (says.starts_with("19") || says.starts_with("20"));
        near.iter().filter(|_| year).map(|l| upto_next(&lines, l, "")).find(|(_, text)| text.contains(&says)).map(|e| e.0)
    })?;
    Some(Rect::new(found.x0 - MARGIN, found.y0 - 1.0, found.x1 + MARGIN, found.y1 + 1.0))
}

type Line = (Rect, String);

/// The entry that begins with the line `first`, up to the one after it: its place and its words.
fn upto_next(lines: &[Line], first: &Line, says: &str) -> (Rect, String) {
    let (first, begins) = (first.0, &first.1);
    let high = first.height().max(1.0);
    let mut under: Vec<&Line> = lines.iter().filter(|(r, _)| r.y0 > first.y0 + high * 0.5 && r.y0 < first.y0 + ENTRY && r.x0 < first.x1 && r.x1 > first.x0).collect();
    under.sort_by(|a, b| a.0.y0.total_cmp(&b.0.y0));
    let next = says.parse::<u32>().ok().map(|n| (n + 1).to_string());
    let (mut all, mut text) = (first, begins.clone());
    for (r, t) in under {
        let other = match &next {
            Some(n) => mark(t) == *n,
            // Without numbers, an entry hangs out to the left of its later lines.
            None => r.x0 < first.x0 + 1.0,
        };
        if other || r.y0 - all.y1 > high || r.height() > high * 1.6 {
            break;
        }
        all = Rect::new(all.x0.min(r.x0), all.y0, all.x1.max(r.x1), all.y1.max(r.y1));
        text.push(' ');
        text.push_str(t);
    }
    (all, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_is_told_by_its_number_or_its_author() {
        for (says, is) in [("[12]", "12"), ("11 12", "11"), ("2a", "2"), ("Li and Durbin", "Li"), ("12.", "12"), ("(", "")] {
            assert_eq!(mark(says), is, "{says}");
        }
        assert_eq!((number("figures 2 and 3").as_deref(), number("figure")), (Some("2"), None));
    }

    #[test]
    fn an_entry_ends_where_the_next_begins() {
        let line = |x: f32, y: f32, t: &str| (Rect::new(x, y, x + 200.0, y + 9.0), t.to_string());
        let numbered = [line(50.0, 100.0, "11. Li, H. A tool"), line(65.0, 110.0, "for reads (2009)."), line(50.0, 120.0, "12. Love, M."), line(320.0, 110.0, "40. Another column")];
        let (r, text) = upto_next(&numbered, &numbered[0], "11");
        assert_eq!((r.y0, r.y1, r.x1, text.as_str()), (100.0, 119.0, 265.0, "11. Li, H. A tool for reads (2009)."));
        let named = [line(50.0, 100.0, "Li, H. (2009). A tool"), line(60.0, 110.0, "for reads."), line(50.0, 120.0, "Love, M. (2014).")];
        assert_eq!(upto_next(&named, &named[0], "Li").1, "Li, H. (2009). A tool for reads.");
    }
}
