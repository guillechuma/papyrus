//! Page references in Claude's readings: `[p. 5]`, `[pp. 5–6]`, `[p. 5, 7]`.
//!
//! The extracted text marks each PDF page with `<!-- page N -->`, and Claude cites those numbers
//! (the PDF's own pages, not the journal's printed ones). References are checked against the
//! PDF's page count when a reading is saved, then shown as links: to the PDF tab in the app,
//! and to `key.pdf#page=N` in the Obsidian note.

use crate::model::Summary;
use serde_json::Value;

/// One reference: its pages, as `(first, last)` ranges.
#[derive(Clone, Debug, PartialEq)]
pub struct Cite {
    pub ranges: Vec<(u32, u32)>,
}

impl Cite {
    /// The page to open: the first one cited.
    pub fn first(&self) -> u32 {
        self.ranges[0].0
    }

    /// "5", "5–6", "5, 7".
    pub fn label(&self) -> String {
        self.ranges.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}–{b}") }).collect::<Vec<_>>().join(", ")
    }

    /// "p. 5" or "pp. 5–6".
    pub fn short(&self) -> String {
        let many = self.ranges.len() > 1 || self.ranges[0].0 != self.ranges[0].1;
        format!("{} {}", if many { "pp." } else { "p." }, self.label())
    }
}

/// A paper's text by page. Text that didn't come from a PDF has no pages: it is one part.
pub fn by_page(text: &str) -> Vec<(Option<u32>, &str)> {
    let mut parts = text.split("<!-- page ");
    let head = parts.next().unwrap_or_default();
    let mut pages: Vec<(Option<u32>, &str)> = parts
        .filter_map(|part| {
            let (n, rest) = part.split_once(" -->")?;
            Some((Some(n.trim().parse().ok()?), rest.trim()))
        })
        .collect();
    if pages.is_empty() || !head.trim().is_empty() {
        pages.insert(0, (None, head.trim()));
    }
    pages
}

/// How many pages the extracted text marks (0 for text that came without pages).
pub fn count(text: &str) -> u32 {
    text.matches("<!-- page ").count() as u32
}

/// Parse `[p. …]` at the start of `s`. Returns the reference and its length.
fn parse(s: &str) -> Option<(Cite, usize)> {
    let b = s.as_bytes();
    let mut i = 1; // past '['
    let word = if s[i..].starts_with("pp.") || s[i..].starts_with("Pp.") {
        3
    } else if s[i..].starts_with("p.") || s[i..].starts_with("P.") {
        2
    } else {
        return None;
    };
    i += word;
    let mut ranges = Vec::new();
    loop {
        while b.get(i) == Some(&b' ') {
            i += 1;
        }
        let num = |i: &mut usize| -> Option<u32> {
            let start = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
            s[start..*i].parse().ok()
        };
        let a = num(&mut i)?;
        let mut z = a;
        let rest = &s[i..];
        let dash = ["–", "—", "-"].iter().find(|d| rest.starts_with(**d)).map(|d| d.len());
        if let Some(d) = dash {
            i += d;
            z = num(&mut i)?;
        }
        if a == 0 || z < a {
            return None;
        }
        ranges.push((a, z));
        while b.get(i) == Some(&b' ') {
            i += 1;
        }
        match b.get(i) {
            Some(b',' | b';') => i += 1,
            Some(b']') => {
                i += 1;
                break;
            }
            _ => return None,
        }
    }
    // Already a Markdown link (`[p. 5](…)`): leave it.
    if matches!(b.get(i), Some(b'(' | b'[')) {
        return None;
    }
    Some((Cite { ranges }, i))
}

/// Rewrite every reference in `text` with `f`; `None` keeps it as written.
pub fn map(text: &str, mut f: impl FnMut(&Cite) -> Option<String>) -> String {
    if !text.contains("[p") && !text.contains("[P") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match parse(rest) {
            Some((cite, len)) => {
                match f(&cite) {
                    Some(r) => {
                        // A dropped reference takes the space before it along.
                        if r.is_empty() && out.ends_with(' ') {
                            out.pop();
                        }
                        out.push_str(&r);
                    }
                    None => out.push_str(&rest[..len]),
                }
                rest = &rest[len..];
            }
            None => {
                out.push('[');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Only present a quotation when it occurs on the page opened by the evidence link.
/// Ignore layout whitespace, never changes to words, punctuation, signs or numbers.
/// Matching the text does not establish that it supports the interpretation.
pub(crate) fn check_excerpts(s: &mut Summary, text: &str) {
    if s.key_findings.iter().all(|f| f.excerpt.is_empty()) {
        return;
    }
    let pages = by_page(text);
    for f in &mut s.key_findings {
        let excerpt = std::mem::take(&mut f.excerpt);
        let words: Vec<_> = excerpt.split_whitespace().take(31).collect();
        if !(5..=30).contains(&words.len()) || excerpt.len() > 512 {
            continue;
        }
        let Some(page) = f.evidence.match_indices('[').find_map(|(i, _)| parse(&f.evidence[i..]).map(|(c, _)| c.first())) else { continue };
        if let Some((_, body)) = pages.iter().find(|(n, _)| *n == Some(page))
            && body.split_whitespace().collect::<Vec<_>>().windows(words.len()).any(|window| window == words)
        {
            f.excerpt = words.join(" ");
        }
    }
}

/// Keep only pages the PDF has (none at all when the text had no pages), and take references
/// out of the TL;DR, which is shown as plain text.
pub fn check_summary(s: &mut Summary, pages: u32) {
    let keep = |text: &str| {
        map(text, |c| {
            let ranges: Vec<(u32, u32)> = c.ranges.iter().copied().filter(|&(_, z)| z <= pages).collect();
            if ranges.is_empty() {
                Some(String::new())
            } else if ranges.len() == c.ranges.len() {
                None
            } else {
                Some(format!("[{}]", Cite { ranges }.short()))
            }
        })
    };
    if let Ok(mut v) = serde_json::to_value(&*s) {
        walk(&mut v, &keep);
        if let Ok(new) = serde_json::from_value(v) {
            *s = new;
        }
    }
    s.tldr = map(&s.tldr, |_| Some(String::new()));
}

fn walk(v: &mut Value, f: &dyn Fn(&str) -> String) {
    match v {
        Value::String(s) => {
            let new = f(s);
            if new != *s {
                *s = new;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| walk(x, f)),
        Value::Object(o) => o.values_mut().for_each(|x| walk(x, f)),
        _ => {}
    }
}

/// References as Obsidian links into the paper's PDF (`file` is its file name), or plain
/// "(p. 5)" when there is no PDF.
pub fn obsidian(text: &str, file: Option<&str>) -> String {
    map(text, |c| {
        Some(match file {
            Some(f) => format!("([[{f}#page={}|{}]])", c.first(), c.short()),
            None => format!("({})", c.short()),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_found_and_others_left_alone() {
        let t = "Overlap 21/100 vs 81/100 [p. 7]. Ranges [pp. 3–4] and [p. 5, 9] and [P.2]. Not refs: [1], [p. x], [link](u), [p. 5](page:5), [pp. 4-2].";
        let found: Vec<String> = {
            let mut v = Vec::new();
            map(t, |c| {
                v.push(c.short());
                None
            });
            v
        };
        assert_eq!(found, vec!["p. 7", "pp. 3–4", "pp. 5, 9", "p. 2"]);
        assert_eq!(map(t, |_| None), t, "unchanged when nothing is replaced");
    }

    #[test]
    fn excerpts_need_the_exact_text_on_the_cited_page() {
        let text = "<!-- page 1 -->\nTreatment reduced\n mortality by 12%.\n<!-- page 2 -->\nA different finding appeared here.";
        let quote = "Treatment reduced mortality by 12%.";
        for (page, excerpt, keep) in [
            ("[p. 1]", quote, true),
            ("[pp. 1–2]", quote, true),
            ("[p. 2]", quote, false),
            ("[p. 1]", "Treatment reduced mortality by 21%.", false),
            ("[p. 1]", "Treatment reduced mortality by 1", false),
            ("[p. 1]", "mortality by 12%. A different finding", false),
            ("", quote, false),
        ] {
            let f = crate::model::Finding { evidence: page.into(), excerpt: excerpt.into(), ..Default::default() };
            let mut s = Summary { key_findings: vec![f], ..Default::default() };
            check_excerpts(&mut s, text);
            assert_eq!(s.key_findings[0].excerpt, if keep { quote } else { "" });
        }
    }

    #[test]
    fn pages_the_pdf_lacks_are_dropped() {
        let mut s = Summary { tldr: "Short [p. 2].".into(), results: "A [p. 3]. B [p. 40]. C [pp. 2, 40].".into(), ..Summary::default() };
        check_summary(&mut s, 21);
        assert_eq!(s.results, "A [p. 3]. B. C [p. 2].");
        assert_eq!(s.tldr, "Short.");
        let mut s = Summary { results: "From XML [p. 3].".into(), ..Summary::default() };
        check_summary(&mut s, 0);
        assert_eq!(s.results, "From XML.");
    }

    #[test]
    fn notes_link_into_the_pdf() {
        assert_eq!(obsidian("Fig. 3 [pp. 6–7].", Some("love2014moderated.pdf")), "Fig. 3 ([[love2014moderated.pdf#page=6|pp. 6–7]]).");
        assert_eq!(obsidian("Fig. 3 [p. 6].", None), "Fig. 3 (p. 6).");
        assert_eq!(count("<!-- page 1 -->\na\n<!-- page 2 -->\nb"), 2);
    }
}
