//! The commands that show the library.

use crate::args::Filter;
use crate::out::{NOT_FOUND, fail, not_found, say, say_json};
use crate::{Ctx, count};
use anyhow::Result;
use papyrus_core::model::relation_label;
use papyrus_core::pages::by_page;
use papyrus_core::{Comparison, Conversation, Highlight, Paper, ReadState, Status};
use serde_json::{Value, json};

/// A paper as lists give it.
pub fn paper_json(p: &Paper) -> Value {
    json!({
        "key": p.key,
        "title": p.display_title(),
        "authors": p.authors,
        "year": p.year,
        "venue": p.venue,
        "doi": p.doi,
        "url": p.url,
        "tldr": p.summary.as_ref().map(|s| s.tldr.as_str()).filter(|t| !t.is_empty()),
        "status": p.status.as_str(),
        "status_detail": p.status_detail,
        "mark": mark(p.read_state),
        "starred": p.starred,
        "tags": p.tags,
        "collections": p.collections,
        "added_at": p.added_at,
    })
}

fn mark(m: ReadState) -> &'static str {
    if m == ReadState::None { "none" } else { m.as_str() }
}

fn line(p: &Paper) -> String {
    format!("{:<15} {:<28} {:<5} {}  [{}]", p.status.label(), p.key, p.year.map(|y| y.to_string()).unwrap_or_default(), p.display_title(), p.tags.join(", "))
}

pub fn list(c: &Ctx, f: Filter) -> Result<()> {
    let tags: Vec<String> = f.tag.iter().map(|t| papyrus_core::db::norm_tag(t)).collect();
    let mark = f.mark.map(ReadState::from);
    let papers: Vec<Paper> = c
        .lib
        .db
        .papers()?
        .into_iter()
        .filter(|p| {
            tags.iter().all(|t| p.tags.contains(t))
                && f.collection.as_ref().is_none_or(|n| p.collections.contains(n))
                && f.status.as_ref().is_none_or(|s| s.0.contains(&p.status))
                && mark.is_none_or(|m| p.read_state == m)
                && (!f.starred || p.starred)
                && f.year.is_none_or(|(a, b)| p.year.is_some_and(|y| (a as i32..=b as i32).contains(&y)))
        })
        .take(f.limit.unwrap_or(usize::MAX))
        .collect();
    if c.json {
        say_json(&papers.iter().map(paper_json).collect());
    } else {
        papers.iter().for_each(|p| say(line(p)));
    }
    Ok(())
}

pub fn highlight_json(h: &Highlight) -> Value {
    json!({ "id": h.uid, "page": h.page + 1, "quote": h.quote, "comment": h.comment, "created_at": h.created_at })
}

pub fn show(c: &Ctx, keys: &[String]) -> Result<()> {
    let papers = c.papers(keys)?;
    if !c.json {
        for p in &papers {
            say(c.lib.note_markdown(p)?);
        }
        return Ok(());
    }
    let all = papers.iter().map(|p| full(c, p)).collect::<Result<Vec<_>>>()?;
    say_json(&Value::Array(all));
    Ok(())
}

/// Everything about a paper.
fn full(c: &Ctx, p: &Paper) -> Result<Value> {
    let x = c.lib.note_context(p)?;
    let pair = |v: &[(String, String)]| -> Value { v.iter().map(|(key, title)| json!({ "key": key, "title": title })).collect() };
    let file = |path: std::path::PathBuf| path.is_file().then_some(path);
    let mut v = paper_json(p);
    v["abstract"] = json!(p.abstract_);
    v["reading"] = json!(p.summary);
    v["notes"] = json!(p.user_notes);
    v["highlights"] = x.highlights.iter().map(highlight_json).collect();
    v["links"] = x.links.iter().map(|l| json!({ "key": l.other_key, "title": l.other_title, "relation": relation_label(&l.relation, l.outgoing), "note": l.note })).collect();
    v["cites"] = pair(&x.cites);
    v["cited_by"] = pair(&x.cited_by);
    v["files"] = json!({ "pdf": c.lib.pdf_path(p), "text": file(c.lib.text_path(&p.key)), "note": file(c.lib.note_path(&p.key)) });
    Ok(v)
}

pub fn search(c: &Ctx, words: &str, limit: usize) -> Result<()> {
    c.lib.index_texts()?;
    let hits = c.lib.db.search(words)?.into_iter().take(limit).map(|h| Ok((c.lib.db.paper(h.id)?, h.in_text))).collect::<Result<Vec<_>>>()?;
    if c.json {
        let one = |(p, in_text): &(Paper, bool)| {
            let mut v = paper_json(p);
            v["in_full_text"] = json!(in_text);
            v
        };
        say_json(&hits.iter().map(one).collect());
    } else {
        hits.iter().for_each(|(p, in_text)| say(format!("{:<28} {}{}", p.key, p.display_title(), if *in_text { "  [in the full text]" } else { "" })));
    }
    Ok(())
}

/// A paper's extracted text, brought from the home base if it isn't here.
fn text_of(c: &Ctx, p: &Paper) -> Result<Option<String>> {
    let path = c.lib.text_path(&p.key);
    if !path.is_file() && c.lib.files_away(p.id)? {
        c.lib.fetch_paper(p.id)?;
    }
    Ok(std::fs::read_to_string(path).ok())
}

pub fn text(c: &Ctx, key: &str, range: Option<(u32, u32)>) -> Result<()> {
    let p = c.paper(key)?;
    let text = text_of(c, &p)?.ok_or_else(|| not_found(format!("{} has no text yet ({})", p.key, p.status.label())))?;
    let mut pages = by_page(&text);
    let last = pages.iter().filter_map(|(n, _)| *n).max();
    if let Some((a, b)) = range {
        pages.retain(|(n, _)| n.is_some_and(|n| (a..=b).contains(&n)));
        if pages.is_empty() {
            return Err(fail(NOT_FOUND, match last {
                Some(n) => format!("{} has {}", p.key, count(n as usize, "page")),
                None => format!("{}'s text has no pages: it didn't come from a PDF", p.key),
            }));
        }
    }
    if c.json {
        let pages: Value = pages.iter().map(|(n, t)| json!({ "page": n, "text": t })).collect();
        say_json(&json!({ "key": p.key, "page_count": last, "pages": pages }));
    } else {
        for (n, t) in pages {
            if let Some(n) = n {
                say(format!("<!-- page {n} -->\n"));
            }
            say(format!("{t}\n"));
        }
    }
    Ok(())
}

/// The longest passage shown, in characters.
const PASSAGE: usize = 1200;

/// The paragraphs of a text that hold every word, with their page.
fn passages(text: &str, words: &[String]) -> Vec<(Option<u32>, String)> {
    let mut found = Vec::new();
    for (page, t) in by_page(text) {
        for para in t.split("\n\n") {
            let lower = para.to_lowercase();
            if words.iter().all(|w| lower.contains(w)) {
                found.push((page, around(para.trim(), &words[0])));
            }
        }
    }
    found
}

/// `para`, or the part of a very long one around `word`.
fn around(para: &str, word: &str) -> String {
    let chars: Vec<char> = para.chars().collect();
    if chars.len() <= PASSAGE {
        return para.to_string();
    }
    let lower = para.to_lowercase();
    let at = lower.find(word).map_or(0, |b| lower[..b].chars().count());
    let from = at.saturating_sub(PASSAGE / 2).min(chars.len() - PASSAGE);
    let part: String = chars[from..from + PASSAGE].iter().collect();
    format!("{}{part}{}", if from > 0 { "…" } else { "" }, if from + PASSAGE < chars.len() { "…" } else { "" })
}

pub fn find_in_text(c: &Ctx, key: Option<&str>, words: &str, limit: usize) -> Result<()> {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Err(fail(crate::out::TYPED_WRONG, "--find needs words to look for"));
    }
    let papers = match key {
        Some(k) => vec![c.paper(k)?],
        None => c.lib.db.papers()?,
    };
    let (mut hits, mut without) = (Vec::new(), 0);
    for p in &papers {
        // Across the library, only what is here is searched: texts are kept on every device.
        let text = if key.is_some() { text_of(c, p)? } else { std::fs::read_to_string(c.lib.text_path(&p.key)).ok() };
        match text {
            Some(t) => hits.extend(passages(&t, &words).into_iter().map(|(page, passage)| (p, page, passage))),
            None => without += 1,
        }
    }
    let more = hits.len().saturating_sub(limit);
    hits.truncate(limit);
    if c.json {
        let found: Value = hits.iter().map(|(p, page, t)| json!({ "key": p.key, "title": p.display_title(), "page": page, "passage": t })).collect();
        say_json(&json!({ "passages": found, "more": more, "papers_without_text": without }));
        return Ok(());
    }
    for (p, page, t) in hits {
        say(format!("{}{}\n{t}\n", p.key, page.map(|n| format!(", p. {n}")).unwrap_or_default()));
    }
    if more > 0 {
        eprintln!("{more} more: raise --limit to see them");
    }
    if without > 0 {
        eprintln!("{} without text", count(without, "paper"));
    }
    Ok(())
}

pub fn figures(c: &Ctx, keys: &[String], again: bool) -> Result<()> {
    let mut all = Vec::new();
    for p in c.papers(keys)? {
        if c.lib.files_away(p.id)? {
            c.lib.fetch_paper(p.id)?;
        }
        let dir = c.lib.figures_dir(&p.key);
        if again {
            if c.lib.pdf_path(&p).is_none() {
                return Err(not_found(format!("{} has no PDF", p.key)));
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
        let figs = c.lib.figures(&p)?;
        if again {
            c.lib.write_note(&c.lib.db.paper(p.id)?)?;
        }
        if c.json {
            all.push(json!({
                "key": p.key,
                "figures": figs.iter().map(|f| json!({ "label": f.label, "page": f.page, "caption": f.caption, "file": dir.join(&f.file), "width": f.width, "height": f.height })).collect::<Value>(),
            }));
            continue;
        }
        say(format!("{}: {} in {}", p.key, count(figs.len(), "figure"), dir.display()));
        for f in figs {
            let cap: String = f.caption.chars().take(70).collect();
            say(format!("  {:<10} p. {:<3} {}  {cap}", f.label, f.page, f.file));
        }
    }
    if c.json {
        say_json(&Value::Array(all));
    }
    Ok(())
}

pub fn pdf(c: &Ctx, key: &str) -> Result<()> {
    let p = c.paper(key)?;
    if c.lib.pdf_path(&p).is_none() && c.lib.files_away(p.id)? {
        c.lib.fetch_paper(p.id)?;
    }
    let path = c.lib.pdf_path(&p).ok_or_else(|| not_found(format!("{} has no PDF", p.key)))?;
    if c.json {
        say_json(&json!({ "key": p.key, "pdf": path }));
    } else {
        say(path.display());
    }
    Ok(())
}

pub fn refs(c: &Ctx, key: &str) -> Result<()> {
    let db = &c.lib.db;
    let p = c.paper(key)?;
    let refs = if db.refs_fetched(p.id)? { db.refs_of(p.id)? } else { c.lib.fetch_refs(p.id)? };
    let here = |id: Option<i64>| id.and_then(|id| db.paper(id).ok()).map(|o| o.key);
    if c.json {
        say_json(&refs.iter().map(|r| json!({ "text": r.text, "doi": r.doi, "key": here(r.in_library) })).collect());
        return Ok(());
    }
    for (i, r) in refs.iter().enumerate() {
        let mark = here(r.in_library).map(|k| format!("  [in library: {k}]")).unwrap_or_default();
        say(format!("{:>3}. {}{}{mark}", i + 1, r.text, r.doi.as_ref().map(|d| format!(" doi:{d}")).unwrap_or_default()));
    }
    if refs.is_empty() {
        eprintln!("No reference list (Crossref has none for this paper).");
    }
    Ok(())
}

pub fn bib(c: &Ctx, keys: &[String]) -> Result<()> {
    let papers = if keys.is_empty() { c.lib.db.papers()? } else { c.papers(keys)? };
    if c.json {
        say_json(&papers.iter().map(|p| json!({ "key": p.key, "bibtex": p.bibtex() })).collect());
    } else {
        papers.iter().for_each(|p| say(p.bibtex()));
    }
    Ok(())
}

pub fn status(c: &Ctx) -> Result<()> {
    let papers = c.lib.db.papers()?;
    let of = |f: &dyn Fn(Status) -> bool| papers.iter().filter(|p| f(p.status)).count();
    let waiting = c.lib.waiting_for_home()?;
    let since: i64 = c.lib.db.meta("since")?.and_then(|s| s.parse().ok()).unwrap_or(0);
    let synced: Option<i64> = c.lib.db.meta("synced_at")?.and_then(|s| s.parse().ok());
    let counts = [
        ("ready", of(&|s| s == Status::Ready)),
        ("busy", of(&|s| s.busy())),
        ("unread", of(&|s| s == Status::Unread)),
        ("needs_pdf", of(&|s| s == Status::NeedsPdf)),
        ("failed", of(&|s| s == Status::Failed)),
    ];
    let asked = c.home.as_ref().map(|h| c.lib.status_of(h).and_then(|s| Ok((s, h.queue()?))));
    if c.json {
        let mut v = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "library": c.lib.root,
            "papers": { "total": papers.len() },
            "reader": c.lib.config.describe_reader(),
            "home_base": null,
            "queue": null,
            "waiting_to_send": waiting,
        });
        counts.iter().for_each(|(name, n)| v["papers"][*name] = json!(n));
        if let (Some(h), Some(r)) = (&c.home, asked) {
            v["home_base"] = json!({ "url": h.url(), "reached": r.is_ok(), "synced_at": synced });
            match r {
                Ok((s, q)) => {
                    v["reader"] = json!(s.reader);
                    v["home_base"]["version"] = json!(s.version);
                    v["home_base"]["up_to_date"] = json!(s.latest == since && !s.went_back);
                    v["queue"] = json!(q);
                }
                Err(e) => v["home_base"]["error"] = json!(format!("{e:#}")),
            }
        }
        say_json(&v);
        return Ok(());
    }
    say(format!("Library    {} ({})", c.lib.root.display(), count(papers.len(), "paper")));
    let parts: Vec<String> = counts.iter().filter(|(_, n)| *n > 0).map(|(name, n)| format!("{n} {}", name.replace("needs_pdf", "without a PDF").replace("busy", "being read or waiting").replace("unread", "not read yet"))).collect();
    if !parts.is_empty() {
        say(format!("           {}", parts.join(", ")));
    }
    match (&c.home, asked) {
        (Some(h), Some(Ok((s, q)))) => {
            say(format!("Home base  {}, {}", h.url(), if s.latest == since { "up to date" } else { "has changes this copy lacks (run sync)" }));
            say(format!("Reader     {}", s.reader));
            crate::edit::say_queue(&q);
        }
        (Some(_), Some(Err(e))) => say(format!("Home base  {e:#}")),
        _ => say(format!("Reader     {}", c.lib.config.describe_reader())),
    }
    waiting.iter().for_each(|w| say(format!("To send    {w}")));
    Ok(())
}

pub fn tags(c: &Ctx) -> Result<()> {
    let tags = c.lib.db.tag_counts()?;
    if c.json {
        say_json(&tags.iter().map(|t| json!({ "tag": t.tag, "count": t.count })).collect());
    } else {
        tags.iter().for_each(|t| say(format!("{:>4}  {}", t.count, t.tag)));
    }
    Ok(())
}

pub fn collections(c: &Ctx) -> Result<()> {
    let all = c.lib.db.collections()?;
    if c.json {
        say_json(&all.iter().map(|x| json!({ "name": x.name, "count": x.count })).collect());
    } else {
        all.iter().for_each(|x| say(format!("{:>4}  {}", x.count, x.name)));
    }
    Ok(())
}

pub fn highlights(c: &Ctx, key: &str) -> Result<()> {
    let all = c.lib.db.highlights_of(c.paper(key)?.id)?;
    if c.json {
        say_json(&all.iter().map(highlight_json).collect());
    } else {
        for h in &all {
            say(format!("{}  p. {}  {}{}", h.uid, h.page + 1, h.quote, if h.comment.is_empty() { String::new() } else { format!("\n    {}", h.comment) }));
        }
    }
    Ok(())
}

pub fn find(c: &Ctx, words: &str) -> Result<()> {
    let found = c.lib.find(words)?;
    let here = |ident: &str| {
        let doi = ident.strip_prefix("arXiv:").map(|a| format!("10.48550/arXiv.{a}")).unwrap_or_else(|| ident.to_string());
        c.lib.db.find_by_doi(&doi).ok().flatten().map(|p| p.key)
    };
    if c.json {
        say_json(
            &found
                .iter()
                .map(|f| json!({ "add": f.ident, "title": f.title, "authors": f.authors, "date": f.date, "source": f.source, "abstract": f.abstract_, "url": f.url, "cited": f.cited, "key": here(&f.ident) }))
                .collect(),
        );
        return Ok(());
    }
    for f in found {
        say(format!("{:<34} {}  {}{}", f.ident, f.date.get(..4).unwrap_or("    "), f.title, here(&f.ident).map(|k| format!("  [in library: {k}]")).unwrap_or_default()));
    }
    Ok(())
}

pub fn answers(c: &Ctx) -> Result<()> {
    let all = c.lib.answers();
    if c.json {
        say_json(&all.iter().enumerate().map(|(i, x)| answer_json(i + 1, x)).collect());
        return Ok(());
    }
    for (i, x) in all.iter().enumerate() {
        let more = x.turns.len() - 1;
        say(format!("{:>3}. {}{}", i + 1, x.title().split_whitespace().collect::<Vec<_>>().join(" "), if more == 0 { String::new() } else { format!("  (+{})", count(more, "follow-up")) }));
    }
    Ok(())
}

fn answer_json(number: usize, x: &Conversation) -> Value {
    let turns: Vec<Value> = x.turns.iter().map(|t| json!({ "question": t.question, "answer": t.answer })).collect();
    json!({ "number": number, "asked_at": x.asked, "file": x.path, "turns": turns })
}

/// The saved conversation `number` in the list.
pub fn answer(c: &Ctx, number: usize) -> Result<Conversation> {
    let all = c.lib.answers();
    let n = all.len();
    number.checked_sub(1).and_then(|i| all.into_iter().nth(i)).ok_or_else(|| not_found(format!("No answer {number}: there {} {}", if n == 1 { "is" } else { "are" }, count(n, "answer"))))
}

pub fn show_answer(c: &Ctx, number: usize) -> Result<()> {
    let x = answer(c, number)?;
    if c.json {
        say_json(&answer_json(number, &x));
    } else {
        say(x.turns.iter().map(|t| format!("# {}\n\n{}", t.question, t.answer)).collect::<Vec<_>>().join("\n\n"));
    }
    Ok(())
}

pub fn comparisons(c: &Ctx) -> Result<()> {
    let all = c.lib.comparisons();
    if c.json {
        say_json(&all.iter().enumerate().map(|(i, x)| comparison_json(i + 1, x)).collect());
        return Ok(());
    }
    for (i, x) in all.iter().enumerate() {
        say(format!("{:>3}. {}{}", i + 1, x.papers.join(" vs "), if x.focus.is_empty() { String::new() } else { format!(" ({})", x.focus) }));
    }
    Ok(())
}

fn comparison_json(number: usize, x: &Comparison) -> Value {
    json!({ "number": number, "papers": x.papers, "focus": x.focus, "created_at": x.generated, "file": x.path, "text": x.text })
}

/// The saved comparison `number` in the list.
pub fn comparison(c: &Ctx, number: usize) -> Result<Comparison> {
    let all = c.lib.comparisons();
    let n = all.len();
    number.checked_sub(1).and_then(|i| all.into_iter().nth(i)).ok_or_else(|| not_found(format!("No comparison {number}: there {} {}", if n == 1 { "is" } else { "are" }, count(n, "comparison"))))
}

pub fn show_comparison(c: &Ctx, number: usize) -> Result<()> {
    let x = comparison(c, number)?;
    if c.json { say_json(&comparison_json(number, &x)) } else { say(&x.text) }
    Ok(())
}

pub fn feeds(c: &Ctx) -> Result<()> {
    let mut all = Vec::new();
    for f in c.lib.db.feeds()? {
        let new: Vec<_> = c.lib.db.items_of_feed(f.id)?.into_iter().filter(|i| !i.seen && !i.dismissed).collect();
        if c.json {
            let papers: Value = new.iter().map(|i| json!({ "add": i.ident, "title": i.title, "authors": i.authors, "date": i.date, "source": i.source, "abstract": i.abstract_, "url": i.url })).collect();
            all.push(json!({ "topic": f.query, "sources": f.sources, "checked_at": f.checked_at, "new": papers }));
            continue;
        }
        say(format!("{:>3} new  {}  [{}]", new.len(), f.query, f.sources.join(", ")));
        for i in new.iter().take(40) {
            say(format!("  {}  {:<10}  {}  ({})", i.date, i.source, i.title, i.ident));
        }
    }
    if c.json {
        say_json(&Value::Array(all));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_split_by_page() {
        let t = "<!-- page 1 -->\n\nSeeds are\n\nextended\n\n<!-- page 2 -->\n\nReads and seeds";
        assert_eq!(by_page(t), [(Some(1), "Seeds are\n\nextended"), (Some(2), "Reads and seeds")]);
        assert_eq!(by_page("From an article's XML"), [(None, "From an article's XML")]);
        assert_eq!(passages(t, &["seeds".into()]), [(Some(1), "Seeds are".to_string()), (Some(2), "Reads and seeds".to_string())]);
        assert_eq!(passages(t, &["seeds".into(), "reads".into()]).len(), 1);
    }

    #[test]
    fn a_long_passage_is_cut_around_the_word() {
        let long = format!("{}İneedle{}", "é ".repeat(2000), " x".repeat(2000));
        let cut = around(&long, "needle");
        assert!(cut.contains("needle") && cut.starts_with('…') && cut.ends_with('…'), "{cut}");
        assert_eq!(cut.chars().count(), PASSAGE + 2);
    }
}
