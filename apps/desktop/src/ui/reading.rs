//! Scientific prose, citations and source excerpts. Keep quoted PDF text literal:
//! a passage containing Markdown or a page number is not itself a link.

use crate::state::App;
use crate::theme;
use papyrus_core::{Paper, Summary, note};
use rune::{El, Tx, col, row, text};
use rune_kit::{Kit, Markdown, MarkdownStyle};

/// `[[key]]` → a link the app can follow, labelled with the paper's title.
pub fn wikilinks(md: &str, s: &App) -> String {
    wikilinks_with(md, s, |p, key| format!("{} ({key})", p.display_title()))
}

/// `[[key]]` → a link labelled "Love 2014", for dense text such as tables.
pub fn wikilinks_short(md: &str, s: &App) -> String {
    wikilinks_with(md, s, |p, key| {
        let family = p.authors.first().and_then(|a| a.split_whitespace().last()).unwrap_or(key);
        match p.year {
            Some(y) => format!("{family} {y}"),
            None => family.to_string(),
        }
    })
}

fn wikilinks_with(md: &str, s: &App, label: impl Fn(&Paper, &str) -> String) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("]]") {
            Some(j) => {
                let key = after[..j].trim();
                let label = s.by_key(key).map_or(key.to_string(), |p| label(p, key));
                out.push_str(&format!("[{}](paper:{key})", label.replace(['[', ']'], "")));
                rest = &after[j + 2..];
            }
            None => {
                out.push_str("[[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `[p. 5]` → a link that opens the PDF at page 5 (plain "(p. 5)" without a PDF).
pub fn page_links(md: &str, has_pdf: bool) -> String {
    papyrus_core::pages::map(md, |c| Some(if has_pdf { format!("([{}](page:{}))", c.short(), c.first()) } else { format!("({})", c.short()) }))
}

fn on_link(s: &mut App, url: &str, tx: &mut Tx) {
    if let Some(page) = url.strip_prefix("page:").and_then(|n| n.parse::<usize>().ok()) {
        s.show_page(page.saturating_sub(1));
    } else if let Some(key) = url.strip_prefix("paper:") {
        s.open_key(key);
    } else {
        let _ = tx.open_url(url);
    }
}

pub fn markdown(s: &App, md: &str, k: &Kit) -> El {
    render(md.to_owned(), &reading_style(s, k))
}

fn reading_style(s: &App, k: &Kit) -> MarkdownStyle {
    // Tables otherwise inherit the paragraph face. Keep headings and code in Open Mono.
    MarkdownStyle::from_kit(k)
        .body_font(s.prose(k))
        .table_font(k.ty.body)
        .heading_color(k.c.text_strong)
        .heading_font(2, theme::section(k))
        .heading_margin(2, theme::SECTION_GAP, 8.0)
        .heading_margin(3, 16.0, 6.0)
        .paragraph_margin(0.0, 12.0)
        .list(24.0, 8.0)
}

fn render(md: String, style: &MarkdownStyle) -> El {
    Markdown::new(md)
        .selectable(true)
        .on_link_tx(on_link)
        // Page references and paper links preview on hover (ui::preview).
        .on_link_hover(|s: &mut App, url: Option<&str>, rect: Option<[f32; 4]>, _: &mut Tx| {
            s.link_hover = match (url, rect) {
                (Some(u), Some(r)) if u.starts_with("page:") || u.starts_with("paper:") => {
                    // The same link keeps its start time.
                    let since = s.link_hover.as_ref().filter(|(x, ..)| x == u).map_or(s.now, |(.., t)| *t);
                    Some((u.to_owned(), r, since))
                }
                _ => None,
            };
        })
        .render(style)
}

/// The one-sentence summary is already in the paper header.
pub fn overview(s: &App, sm: &Summary, has_pdf: bool, k: &Kit) -> El {
    let style = reading_style(s, k);
    let links = |md: &str| page_links(&wikilinks(md.trim(), s), has_pdf);
    let mut out = col().w_full().gap(theme::SECTION_GAP);
    if !sm.research_question.trim().is_empty() {
        out = out.child(col().w_full().gap(8.0)
            .child(theme::heading("Research question", k))
            .child(render(links(&sm.research_question), &style)));
    }
    if !sm.key_findings.is_empty() {
        // Evidence is still reading material, not the small print of a list preview.
        let prose = s.prose(k);
        let evidence_font = rune::TextStyle {
            size: (prose.size - k.text_size(2.0)).max(k.text_size(13.0)),
            line_height: k.text_size(20.0),
            ..prose
        };
        let support = style.clone().body_font(evidence_font).text(k.c.text_muted);
        let mut findings = col().w_full().gap(16.0);
        for (i, finding) in sm.key_findings.iter().enumerate() {
            let mut body = col().shrink().grow(1.0).min_w(0.0).gap(6.0)
                .child(render(links(&finding.finding), &style));
            if !finding.evidence.trim().is_empty() {
                let evidence = format!("**Evidence:** {}", links(&finding.evidence));
                body = body.child(render(evidence, &support).key(format!("evidence-{i}")));
            }
            if !finding.excerpt.trim().is_empty() {
                body = body.child(col().w_full().pl(12.0).gap(4.0)
                    .border_sides([0.0, 0.0, 0.0, 2.0], k.c.border_base)
                    .child(text("Source text").font(k.ty.small_medium).color(k.c.text_muted))
                    .child(text(format!("“{}”", finding.excerpt)).font(evidence_font).color(k.c.text_base).wrap().selectable(true))
                    .key(format!("excerpt-{i}")));
            }
            let number = text(format!("{}.", i + 1)).font(k.ty.ui_medium).color(k.c.text_muted).min_w(20.0).mt(3.0);
            findings = findings.child(row().w_full().gap(8.0).child(number).child(body).key(format!("finding-{i}")));
        }
        out = out.child(col().w_full().gap(8.0).child(theme::heading("Key findings", k)).child(findings));
    }
    let details = note::overview_details(sm);
    if !details.is_empty() {
        out = out.child(render(links(&details), &style));
    }
    out
}
