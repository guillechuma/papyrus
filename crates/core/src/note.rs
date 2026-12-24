//! A paper as Markdown: the note written to `notes/<key>.md` (front matter, Obsidian-style
//! `[[links]]` and `#tags`), built from sections the app also shows on their own.

use crate::model::{LinkView, Paper, Summary};
use crate::sources;
use std::fmt::Write;

fn yaml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn bullets(out: &mut String, items: &[String]) {
    for i in items.iter().filter(|i| !i.trim().is_empty()) {
        writeln!(out, "- {}", i.trim()).ok();
    }
}

fn para(out: &mut String, heading: &str, body: &str) {
    if !body.trim().is_empty() {
        writeln!(out, "## {heading}\n\n{}\n", body.trim()).ok();
    }
}

/// TL;DR, question, findings and numbers, conclusions, significance, then the longer summary:
/// what a reader needs first comes first.
pub fn overview(s: &Summary) -> String {
    let mut out = String::new();
    if !s.tldr.is_empty() {
        writeln!(out, "> **TL;DR** — {}\n", s.tldr.trim()).ok();
    }
    para(&mut out, "Research question", &s.research_question);
    if !s.key_findings.is_empty() {
        out.push_str("## Key findings\n\n");
        for (i, f) in s.key_findings.iter().enumerate() {
            writeln!(out, "{}. {}", i + 1, f.finding.trim()).ok();
            if !f.evidence.trim().is_empty() {
                writeln!(out, "   <br>*Evidence:* {}", f.evidence.trim()).ok();
            }
            if !f.excerpt.is_empty() {
                out.push_str("   <br>*Source text:* “");
                for ch in f.excerpt.chars() {
                    if "\\`*_[]<>$".contains(ch) {
                        out.push('\\');
                    }
                    out.push(ch);
                }
                out.push_str("”\n");
            }
        }
        out.push('\n');
    }
    out.push_str(&overview_details(s));
    out
}

/// The sections following the findings, shared with the structured reading view.
pub fn overview_details(s: &Summary) -> String {
    let mut out = String::new();
    if !s.key_numbers.is_empty() {
        out.push_str("## Key numbers\n\n| Value | Meaning |\n|---|---|\n");
        for n in &s.key_numbers {
            writeln!(out, "| {} | {} |", n.value.replace('|', "\\|"), n.meaning.replace('|', "\\|")).ok();
        }
        out.push('\n');
    }
    para(&mut out, "Conclusions", &s.conclusions);
    para(&mut out, "Why it matters", &s.significance);
    para(&mut out, "In more detail", &s.summary);
    out
}

/// Methods, data and tools.
pub fn methods(s: &Summary) -> String {
    let m = &s.methods;
    let mut out = String::new();
    if !m.study_design.trim().is_empty() {
        writeln!(out, "**Design:** {}\n", m.study_design.trim()).ok();
    }
    // Short, and often what one comes for: before the long parts.
    let said = m.data_code_availability.trim();
    if !said.trim_end_matches('.').eq_ignore_ascii_case("not stated") {
        para(&mut out, "Data & code availability", &sources::link(said));
    }
    para(&mut out, "How it was done", &m.overview);
    if !s.equations.is_empty() {
        out.push_str("## Key equations\n\n");
        for e in &s.equations {
            let tex = e.latex.trim().trim_matches('$').trim();
            if tex.is_empty() {
                continue;
            }
            writeln!(out, "$$\n{tex}\n$$\n").ok();
            if !e.meaning.trim().is_empty() {
                writeln!(out, "{}\n", e.meaning.trim()).ok();
            }
        }
    }
    let datasets: Vec<String> = m.datasets.iter().map(|d| sources::link(d)).collect();
    let lists: [(&str, &Vec<String>); 4] = [
        ("Techniques", &m.techniques),
        ("Organisms & systems", &m.organisms_or_systems),
        ("Datasets", &datasets),
        ("Software & models", &m.software),
    ];
    for (h, items) in lists {
        if !items.is_empty() {
            writeln!(out, "## {h}\n").ok();
            bullets(&mut out, items);
            out.push('\n');
        }
    }
    para(&mut out, "Sample size", &m.sample_size);
    para(&mut out, "Statistics", &m.statistics);
    out
}

/// Detailed results and a critical reading.
pub fn results(s: &Summary) -> String {
    let mut out = String::new();
    para(&mut out, "Results", &s.results);
    for (h, items) in [("Strengths", &s.strengths), ("Limitations", &s.limitations), ("Open questions & next steps", &s.future_directions)] {
        if !items.is_empty() {
            writeln!(out, "## {h}\n").ok();
            bullets(&mut out, items);
            out.push('\n');
        }
    }
    if !s.glossary.is_empty() {
        out.push_str("## Glossary\n\n");
        for t in &s.glossary {
            writeln!(out, "- **{}** — {}", t.term.trim(), t.definition.trim()).ok();
        }
        out.push('\n');
    }
    out
}

/// "Builds on [[key]] — Title: note" lines.
pub fn links(links: &[LinkView]) -> String {
    let mut out = String::new();
    for l in links {
        let rel = crate::model::relation_label(&l.relation, l.outgoing);
        writeln!(out, "- **{rel}** [[{}]] — {}{}", l.other_key, l.other_title, if l.note.is_empty() { String::new() } else { format!(": {}", l.note) }).ok();
    }
    out
}

/// What a note shows besides the paper itself.
#[derive(Default)]
pub struct NoteContext {
    pub links: Vec<LinkView>,
    pub highlights: Vec<crate::model::Highlight>,
    /// Library papers this one cites, and that cite it: `(key, title)`.
    pub cites: Vec<(String, String)>,
    pub cited_by: Vec<(String, String)>,
    /// Its figures, as saved in `figures/<key>/`.
    pub figures: Vec<crate::figures::Figure>,
}

/// The figures, each embedded with its caption and a link to its page.
pub fn figures(key: &str, pdf: Option<&str>, figs: &[crate::figures::Figure]) -> String {
    let mut out = String::new();
    for f in figs {
        let page = match pdf {
            Some(pdf) => format!("[[{pdf}#page={}|p. {}]]", f.page, f.page),
            None => format!("p. {}", f.page),
        };
        let caption = f.caption.strip_prefix(&f.label).map(|r| r.trim_start_matches(['.', ':', ' '])).unwrap_or(&f.caption);
        writeln!(out, "![{}](../figures/{key}/{})

**{}** ({page}). {caption}
", f.label, f.file, f.label).ok();
    }
    out
}

/// Highlights as quotes with their page and comment.
pub fn highlights(hs: &[crate::model::Highlight]) -> String {
    let mut out = String::new();
    for h in hs {
        for line in h.quote.lines() {
            writeln!(out, "> {line}").ok();
        }
        writeln!(out, ">\n> — p. {}", h.page + 1).ok();
        if !h.comment.trim().is_empty() {
            writeln!(out, "\n{}", h.comment.trim()).ok();
        }
        out.push('\n');
    }
    out
}

/// The whole note.
pub fn note(p: &Paper, cx: &NoteContext) -> String {
    let link_views = &cx.links;
    let mut out = String::from("---\n");
    writeln!(out, "title: {}", yaml_str(p.display_title())).ok();
    writeln!(out, "key: {}", p.key).ok();
    if !p.authors.is_empty() {
        writeln!(out, "authors: [{}]", p.authors.iter().map(|a| yaml_str(a)).collect::<Vec<_>>().join(", ")).ok();
    }
    if let Some(y) = p.year {
        writeln!(out, "year: {y}").ok();
    }
    if let Some(v) = &p.venue {
        writeln!(out, "venue: {}", yaml_str(v)).ok();
    }
    if let Some(d) = &p.doi {
        writeln!(out, "doi: {}", yaml_str(d)).ok();
    }
    if let Some(u) = &p.url {
        writeln!(out, "url: {}", yaml_str(u)).ok();
    }
    if !p.tags.is_empty() {
        writeln!(out, "tags: [{}]", p.tags.join(", ")).ok();
    }
    if !p.collections.is_empty() {
        writeln!(out, "collections: [{}]", p.collections.iter().map(|c| yaml_str(c)).collect::<Vec<_>>().join(", ")).ok();
    }
    if let Some(pdf) = &p.pdf {
        writeln!(out, "pdf: {}", yaml_str(&format!("../{pdf}"))).ok();
    }
    writeln!(out, "status: {}", p.status.as_str()).ok();
    if p.read_state != crate::model::ReadState::None {
        writeln!(out, "reading: {}", p.read_state.as_str()).ok();
    }
    if p.starred {
        out.push_str("starred: true\n");
    }
    if let Some(s) = &p.summary {
        if !s.paper_type.is_empty() {
            writeln!(out, "type: {}", yaml_str(&s.paper_type)).ok();
        }
        if !s.field.is_empty() {
            writeln!(out, "field: {}", yaml_str(&s.field)).ok();
        }
        writeln!(out, "summarized_by: {}", s.model).ok();
        if !s.effort.is_empty() {
            writeln!(out, "effort: {}", s.effort).ok();
        }
    }
    out.push_str("---\n\n");
    writeln!(out, "# {}\n", p.display_title()).ok();
    let mut byline = vec![];
    if !p.authors.is_empty() {
        byline.push(p.authors.join(", "));
    }
    if let Some(v) = &p.venue {
        byline.push(format!("*{v}*"));
    }
    if let Some(y) = p.year {
        byline.push(y.to_string());
    }
    if let Some(d) = &p.doi {
        byline.push(format!("[doi:{d}](https://doi.org/{d})"));
    }
    for c in p.summary.as_ref().map(crate::sources::code).unwrap_or_default() {
        byline.push(format!("[{}]({})", c.label, c.url));
    }
    if !byline.is_empty() {
        writeln!(out, "{}\n", byline.join(" · ")).ok();
    }
    if !p.tags.is_empty() {
        writeln!(out, "{}\n", p.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")).ok();
    }
    match &p.summary {
        Some(s) => {
            out.push_str(&overview(s));
            out.push_str("\n# Methods\n\n");
            out.push_str(&methods(s));
            out.push_str("\n# Results & assessment\n\n");
            out.push_str(&results(s));
        }
        None => {
            if let Some(a) = &p.abstract_ {
                para(&mut out, "Abstract", a);
            }
        }
    }
    if !cx.figures.is_empty() {
        out.push_str("\n# Figures\n\n");
        let pdf = p.pdf.as_deref().and_then(|rel| rel.rsplit('/').next());
        out.push_str(&figures(&p.key, pdf, &cx.figures));
    }
    if !link_views.is_empty() || !cx.cites.is_empty() || !cx.cited_by.is_empty() {
        out.push_str("\n# Related in the library\n\n");
        out.push_str(&links(link_views));
        for (key, title) in &cx.cites {
            writeln!(out, "- **cites** [[{key}]] — {title}").ok();
        }
        for (key, title) in &cx.cited_by {
            writeln!(out, "- **cited by** [[{key}]] — {title}").ok();
        }
    }
    if !cx.highlights.is_empty() {
        out.push_str("\n# Highlights\n\n");
        out.push_str(&highlights(&cx.highlights));
    }
    if !p.user_notes.trim().is_empty() {
        writeln!(out, "\n# My notes\n\n{}", p.user_notes.trim()).ok();
    }
    // `[p. 5]` opens the PDF at that page in Obsidian.
    let pdf = p.pdf.as_deref().and_then(|rel| rel.rsplit('/').next());
    crate::pages::obsidian(&out, pdf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Finding;

    #[test]
    fn overview_keeps_evidence_and_details_together_in_exported_markdown() {
        let s = Summary {
            tldr: "Brief.".into(),
            research_question: "Why?".into(),
            key_findings: vec![Finding {
                finding: "A change.".into(),
                evidence: "Measurements [p. 2].".into(),
                excerpt: "Values of x_1 and x_2 increased.".into(),
            }],
            conclusions: "More data needed.".into(),
            ..Default::default()
        };
        assert_eq!(overview_details(&s), "## Conclusions\n\nMore data needed.\n\n");
        assert_eq!(overview(&s), concat!(
            "> **TL;DR** — Brief.\n\n## Research question\n\nWhy?\n\n",
            "## Key findings\n\n1. A change.\n   <br>*Evidence:* Measurements [p. 2].\n",
            "   <br>*Source text:* “Values of x\\_1 and x\\_2 increased.”\n\n",
            "## Conclusions\n\nMore data needed.\n\n",
        ));
    }
}
