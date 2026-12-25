//! The commands that change the library or have papers read. With a home base, an edit applies to
//! this copy and is sent at once; without one, it applies here.

use crate::args::{Wait, Yes};
use crate::out::{AWAY, DONE, FAILED, NOT_YET, TYPED_WRONG, fail, not_found, say, say_json};
use crate::view::paper_json;
use crate::{Ctx, count};
use anyhow::{Result, bail};
use papyrus_core::fetch::{Input, parse_input, resolve_link};
use papyrus_core::homebase::{SyncReport, is_unreachable};
use papyrus_core::library::content_hash;
use papyrus_core::queue::Queue;
use papyrus_core::sync::{self, Op, QueueState};
use papyrus_core::answers::{Turn, follow_up};
use papyrus_core::{Conversation, Paper, Status, expand};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How often the home base is asked while waiting.
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// Stop unless `--yes` was given, saying what would go.
pub fn sure(yes: Yes, what: &str) -> Result<()> {
    if yes.yes { Ok(()) } else { Err(fail(TYPED_WRONG, format!("This would delete {what}. Add --yes to do it"))) }
}

/// Send what waits to the home base and take in what is new, saying what went wrong with files
/// and the like on standard error.
fn send(c: &Ctx) -> Result<SyncReport> {
    let Some(home) = &c.home else { bail!("There is no home base") };
    match c.lib.sync(home) {
        Ok(r) => {
            for e in r.kept_both.iter().chain(&r.rejected).chain(&r.errors) {
                eprintln!("  {e}");
            }
            Ok(r)
        }
        Err(e) => Err(fail(if is_unreachable(&e) { AWAY } else { FAILED }, format!("{e:#}\nSaved here; it is sent at the next sync."))),
    }
}

/// Make edits. Fails if the home base refuses one, or can't be reached: then they wait.
fn make(c: &Ctx, ops: &[Op]) -> Result<()> {
    if c.home.is_none() {
        let queue = Queue::default();
        for op in ops {
            sync::apply(&c.lib, &queue, op)?;
        }
        return Ok(());
    }
    for op in ops {
        c.lib.send(op.clone())?;
    }
    let r = send(c)?;
    if !r.rejected.is_empty() {
        bail!("Not done: {}", r.rejected.join("; "));
    }
    Ok(())
}

/// Make edits and say so.
pub fn edit(c: &Ctx, ops: Vec<Op>) -> Result<()> {
    make(c, &ops)?;
    let done: Vec<String> = ops.iter().map(Op::line).collect();
    if c.json {
        say_json(&json!({ "done": done }));
    } else {
        done.iter().for_each(say);
    }
    Ok(())
}

/// One edit for each paper.
pub fn each(c: &Ctx, keys: &[String], op: impl Fn(String) -> Op) -> Result<()> {
    let ops = c.papers(keys)?.into_iter().map(|p| op(p.key)).collect();
    edit(c, ops)
}

pub fn remove(c: &Ctx, keys: &[String], yes: Yes) -> Result<()> {
    let papers = c.papers(keys)?;
    let named: Vec<String> = papers.iter().map(|p| format!("{} (“{}”)", p.key, p.display_title())).collect();
    sure(yes, &format!("{}, with the PDF, reading, notes and figures, from every device", named.join(", ")))?;
    edit(c, papers.into_iter().map(|p| Op::RemovePaper { key: p.key }).collect())
}

/// Text given on the command line, or `-` for standard input.
pub fn given(text: &str) -> Result<String> {
    Ok(if text == "-" { std::io::read_to_string(std::io::stdin())?.trim_end().to_string() } else { text.to_string() })
}

/// Print a paper's notes, or change them.
pub fn notes(c: &Ctx, key: &str, append: Option<String>, set: Option<String>) -> Result<()> {
    let p = c.paper(key)?;
    let notes = match (append, set) {
        (Some(a), _) if p.user_notes.trim().is_empty() => given(&a)?,
        (Some(a), _) => format!("{}\n\n{}", p.user_notes.trim_end(), given(&a)?),
        (_, Some(s)) => given(&s)?,
        _ => {
            if c.json {
                say_json(&json!({ "key": p.key, "notes": p.user_notes }));
            } else {
                say(&p.user_notes);
            }
            return Ok(());
        }
    };
    edit(c, vec![Op::SetNotes { key: p.key, notes, base: Some(p.user_notes) }])
}

/// What became of a paper that was asked for.
struct Asked {
    /// What was typed, or the paper's key.
    input: String,
    key: Option<String>,
    outcome: &'static str,
    why: Option<String>,
}

impl Asked {
    fn of(input: &str, key: Option<String>, outcome: &'static str) -> Asked {
        Asked { input: input.to_string(), key, outcome, why: None }
    }
}

/// Say what became of the papers asked for. Returns the exit status, given that of the waiting.
fn tell(c: &Ctx, asked: &[Asked], waited: Option<u8>) -> Result<u8> {
    let mut exit = waited.unwrap_or(DONE);
    let mut all = Vec::new();
    for a in asked {
        let p = a.key.as_deref().map(|k| c.lib.db.find_by_any_key(k)).transpose()?.flatten();
        if a.outcome == "refused" && exit == DONE {
            exit = FAILED;
        }
        if c.json {
            all.push(json!({ "input": a.input, "outcome": a.outcome, "error": a.why, "paper": p.as_ref().map(paper_json) }));
            continue;
        }
        let what = a.outcome.replace('_', " ");
        match (&p, &a.why) {
            (_, Some(why)) => eprintln!("{}: {why}", a.input),
            (Some(p), _) => {
                let why = p.status_detail.as_deref().filter(|_| !matches!(p.status, Status::Ready | Status::Queued)).map(|d| format!(": {d}")).unwrap_or_default();
                say(format!("{what:<13} {:<28} {}  [{}{why}]", p.key, p.display_title(), p.status.label()));
            }
            (None, _) => say(format!("{what:<13} {}", a.input)),
        }
    }
    if c.json {
        say_json(&Value::Array(all));
    }
    Ok(exit)
}

/// Read a queued paper here, now.
fn process(c: &Ctx, id: i64) -> Result<()> {
    let key = c.lib.db.paper(id)?.key;
    // Why it failed is on the paper.
    let _ = c.lib.process(id, &mut |s, msg| eprintln!("  [{key}] {:<15} {msg}", s.label()));
    Ok(())
}

/// The exit status for papers that should have been read by now.
fn read_all(papers: &[Paper]) -> u8 {
    if papers.iter().all(|p| p.status == Status::Ready) { DONE } else { FAILED }
}

fn papers_of(c: &Ctx, asked: &[Asked]) -> Result<Vec<Paper>> {
    asked.iter().filter_map(|a| a.key.as_deref()).filter_map(|k| c.lib.db.find_by_any_key(k).transpose()).collect()
}

/// The paper here that `input` adds, where that can be told.
fn paper_for(c: &Ctx, input: &str) -> Option<String> {
    let doi = |d: &str| c.lib.db.find_by_doi(d).ok().flatten();
    let p = match parse_input(input).ok()? {
        Input::Doi(d) => doi(&d),
        Input::Arxiv(a) => doi(&format!("10.48550/arXiv.{a}")),
        Input::PdfFile(f) => c.lib.db.find_by_hash(&content_hash(&std::fs::read(f).ok()?)).ok()?,
        Input::PdfUrl(_) => None,
    };
    p.map(|p| p.key)
}

pub fn add(c: &Ctx, inputs: &[String], wait: Wait) -> Result<u8> {
    // All of them make sense, or none is added.
    for i in inputs {
        parse_input(i).map_err(|e| fail(TYPED_WRONG, format!("{e:#}. To look a paper up by its title, use `find`")))?;
    }
    let mut asked = Vec::new();
    if c.home.is_none() {
        for i in inputs {
            match c.lib.add(&resolve_link(i)) {
                Ok((id, here)) => {
                    if !here {
                        process(c, id)?;
                    }
                    asked.push(Asked::of(i, Some(c.lib.db.paper(id)?.key), if here { "already_here" } else { "added" }));
                }
                Err(e) => asked.push(Asked { why: Some(format!("{e:#}")), ..Asked::of(i, None, "refused") }),
            }
        }
        // One that was here and still waits, unread, was not for this command to read.
        let new: Vec<Paper> = asked.iter().filter(|a| a.outcome == "added").filter_map(|a| c.lib.db.find_by_any_key(a.key.as_deref()?).transpose()).collect::<Result<_>>()?;
        let exit = read_all(&new);
        return tell(c, &asked, Some(exit));
    }
    for i in inputs {
        match c.lib.send_input(&unquoted(i)) {
            Ok(()) => asked.push(Asked::of(i, None, "sent")),
            Err(e) => asked.push(Asked { why: Some(format!("{e:#}")), ..Asked::of(i, None, "refused") }),
        }
    }
    let r = send(c)?;
    for a in asked.iter_mut().filter(|a| a.outcome == "sent") {
        let typed = unquoted(&a.input);
        let name = expand(&typed).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let is_file = expand(&typed).is_file();
        let mine = |i: &str| if is_file { i == name } else { i == typed };
        if let Some((_, id, here)) = r.added.iter().find(|(i, ..)| mine(i)) {
            a.key = id.and_then(|id| c.lib.db.paper(id).ok()).map(|p| p.key);
            a.outcome = if *here { "already_here" } else { "added" };
        } else if let Some(why) = r.rejected.iter().find(|w| w.contains(if is_file { &name } else { &typed })) {
            a.outcome = "refused";
            a.why = Some(why.clone());
        } else {
            // The app, open at the same time, may have sent it first.
            a.key = paper_for(c, &a.input);
        }
    }
    let waited = if wait.wait { Some(wait_for(c, &asked, wait.timeout)?) } else { None };
    tell(c, &asked, waited)
}

/// What was typed, without the quotes or `file://` a paste may bring.
fn unquoted(input: &str) -> String {
    match parse_input(input) {
        Ok(Input::PdfFile(p)) => std::path::absolute(&p).unwrap_or(p).display().to_string(),
        _ => input.trim().to_string(),
    }
}

/// Have papers read: ones that wait unread or failed (`Op::Read`), or one again.
pub fn read(c: &Ctx, keys: &[String], wait: Wait) -> Result<u8> {
    let papers = if keys.is_empty() { c.lib.db.papers()?.into_iter().rev().filter(|p| p.status == Status::Unread).collect() } else { c.papers(keys)? };
    if papers.is_empty() {
        eprintln!("Every paper has been read.");
        return tell(c, &[], None);
    }
    let keys: Vec<String> = papers.iter().map(|p| p.key.clone()).collect();
    if c.home.is_none() {
        for p in &papers {
            process(c, p.id)?;
        }
    } else {
        make(c, &[Op::Read { keys: keys.clone() }])?;
    }
    asked_to_read(c, keys, wait)
}

pub fn reread(c: &Ctx, key: &str, model: Option<String>, effort: Option<String>, wait: Wait) -> Result<u8> {
    let p = c.paper(key)?;
    if let Some(e) = effort.as_deref().filter(|e| !papyrus_core::EFFORTS.contains(e)) {
        return Err(fail(TYPED_WRONG, format!("“{e}” is not a thinking level: {}", papyrus_core::EFFORTS.join(", "))));
    }
    if c.home.is_none() {
        // A reading that fails leaves the one before in place, so say why here.
        c.lib.reread(p.id, model.as_deref(), effort.as_deref(), &mut |s, msg| eprintln!("  [{key}] {:<15} {msg}", s.label()))?;
    } else {
        make(c, &[Op::Reread { key: p.key.clone(), model: model.unwrap_or_default(), effort: effort.unwrap_or_default() }])?;
    }
    asked_to_read(c, vec![p.key], wait)
}

fn asked_to_read(c: &Ctx, keys: Vec<String>, wait: Wait) -> Result<u8> {
    let asked: Vec<Asked> = keys.into_iter().map(|k| Asked::of(&k.clone(), Some(k), if c.home.is_some() { "sent" } else { "done" })).collect();
    let waited = if c.home.is_none() {
        Some(read_all(&papers_of(c, &asked)?))
    } else if wait.wait {
        Some(wait_for(c, &asked, wait.timeout)?)
    } else {
        None
    };
    tell(c, &asked, waited)
}

pub fn wait(c: &Ctx, keys: &[String], timeout: u64) -> Result<u8> {
    let asked: Vec<Asked> = c.papers(keys)?.into_iter().map(|p| Asked::of(&p.key.clone(), Some(p.key), "waited")).collect();
    let exit = wait_for(c, &asked, timeout)?;
    tell(c, &asked, Some(exit))
}

/// Wait until none of the papers is being read or waits to be. Returns the exit status: whether
/// all were read, some couldn't be, or it is still going on.
fn wait_for(c: &Ctx, asked: &[Asked], timeout: u64) -> Result<u8> {
    let started = Instant::now();
    let limit = Duration::from_secs(timeout);
    let mut said = String::new();
    loop {
        if let Some(h) = &c.home {
            c.lib.sync_waiting(h)?;
        }
        let papers = papers_of(c, asked)?;
        let busy: Vec<&Paper> = papers.iter().filter(|p| p.status.busy()).collect();
        // Sent, and which paper it is isn't known yet.
        let unknown = asked.iter().any(|a| a.key.is_none() && a.outcome != "refused");
        if busy.is_empty() {
            if unknown {
                eprintln!("Which paper that is can't be told here: look at `list`.");
                return Ok(NOT_YET);
            }
            // One removed meanwhile was not read.
            return Ok(if papers.len() == asked.len() { read_all(&papers) } else { FAILED });
        }
        let line: Vec<String> = busy.iter().map(|p| format!("{} {}", p.key, p.status.label().to_lowercase())).collect();
        let line = line.join(", ");
        if line != said {
            eprintln!("  {line}");
            said = line;
        }
        if let Some(h) = &c.home {
            let q = h.queue()?;
            let stuck = if q.paused { Some("The reading queue is paused (`queue resume` goes on)".to_string()) } else { q.held.map(|w| format!("Reading waits: {w}")) };
            if let Some(why) = stuck.filter(|_| q.reading.is_none()) {
                eprintln!("{why}");
                return Ok(NOT_YET);
            }
        }
        if started.elapsed() + LOOK_EVERY > limit {
            eprintln!("Still reading after {}", papyrus_core::queue::duration(started.elapsed()));
            return Ok(NOT_YET);
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Without a home base, the queue is the app's own.
pub fn queue(c: &Ctx, op: Option<Op>) -> Result<()> {
    let Some(home) = &c.home else { bail!("Without a home base, the reading queue belongs to the app: see it there") };
    if let Some(op) = op {
        return edit(c, vec![op]);
    }
    let q = home.queue()?;
    if c.json { say_json(&json!(q)) } else { say_queue(&q) }
    Ok(())
}

pub fn say_queue(q: &QueueState) {
    if q.paused {
        say("Queue      paused");
    }
    if let Some(why) = &q.held {
        say(format!("Queue      waits: {why}"));
    }
    match &q.reading {
        Some(r) => say(format!("Reading    {}  {} ({}, {} s)", r.key, r.title, r.model, r.seconds)),
        None if q.waiting.is_empty() => say("Reading    nothing"),
        None => {}
    }
    q.waiting.iter().for_each(|w| say(format!("Waiting    {}  {}", w.key, w.title)));
}

pub fn ask(c: &Ctx, question: &str, number: Option<usize>) -> Result<()> {
    let earlier = number.map(|n| crate::view::answer(c, n)).transpose()?;
    let whole = follow_up(question, earlier.as_ref().map_or(&[], |e| &e.turns));
    let answer = match &c.home {
        Some(h) => h.ask(&whole)?,
        None => c.lib.ask(&whole)?,
    };
    // An answer that can't be saved is still shown.
    let saved = c.lib.save_answer(earlier.as_ref().map(|e| e.path.as_path()), Turn { question: question.into(), answer: answer.clone() });
    if let Err(e) = &saved {
        eprintln!("The answer was not saved: {e:#}");
    }
    let file = saved.ok().map(|s| s.path);
    if c.json {
        let cited: Vec<String> = c.lib.db.papers()?.into_iter().map(|p| p.key).filter(|k| cites(&answer, k)).collect();
        say_json(&json!({ "question": question, "answer": answer, "papers": cited, "file": file }));
    } else {
        say(answer);
        if let Some(f) = file {
            eprintln!("\nSaved to {}", f.display());
        }
    }
    Ok(())
}

/// Delete a saved conversation, which only this device has.
pub fn delete_answer(c: &Ctx, x: &Conversation) -> Result<()> {
    c.lib.remove_answer(&x.path)?;
    let done = format!("Delete the answer to “{}”", x.title());
    if c.json { say_json(&json!({ "done": [done] })) } else { say(done) }
    Ok(())
}

/// Whether an answer names this key as a whole word.
fn cites(answer: &str, key: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    answer.match_indices(key).any(|(i, _)| !word(answer[..i].chars().next_back()) && !word(answer[i + key.len()..].chars().next()))
}

pub fn compare(c: &Ctx, keys: &[String], focus: &str) -> Result<()> {
    let papers = c.papers(keys)?;
    let keys: Vec<String> = papers.iter().map(|p| p.key.clone()).collect();
    let (text, path) = match &c.home {
        // Each device keeps the comparisons it asked for.
        Some(h) => {
            let text = h.compare(&keys, focus)?;
            let path = c.lib.save_comparison(&papers, focus, &text)?;
            (text, path)
        }
        None => c.lib.compare(&papers.iter().map(|p| p.id).collect::<Vec<_>>(), focus)?,
    };
    if c.json {
        say_json(&json!({ "papers": keys, "focus": focus, "text": text, "file": path }));
    } else {
        say(&text);
        eprintln!("\nSaved to {}", path.display());
    }
    Ok(())
}

/// Follow a topic. The home base looks for its papers by itself; without one, look now.
pub fn follow(c: &Ctx, query: String, sources: Vec<String>) -> Result<()> {
    make(c, &[Op::AddFeed { query: query.clone(), sources }])?;
    let new = if c.home.is_none() {
        let feed = c.lib.db.feed_by_query(&query)?.ok_or_else(|| not_found(format!("No topic {query}")))?;
        Some(c.lib.check_feeds(Some(feed.id))?)
    } else {
        None
    };
    say_checked(c, &format!("Following “{query}”"), new);
    Ok(())
}

pub fn check_feeds(c: &Ctx) -> Result<()> {
    let new = if c.home.is_none() {
        Some(c.lib.check_feeds(None)?)
    } else {
        make(c, &[Op::CheckFeeds])?;
        None
    };
    say_checked(c, "Checked", new);
    Ok(())
}

fn say_checked(c: &Ctx, done: &str, new: Option<usize>) {
    if c.json {
        say_json(&json!({ "done": [done], "new": new }));
    } else {
        say(match new {
            Some(n) => format!("{done}: {}", count(n, "new paper")),
            None => format!("{done}: the home base is looking; see `feed --sync` in a minute"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_cites_whole_keys() {
        assert!(cites("BWA is fast [[li2013aligning]].", "li2013aligning"));
        assert!(!cites("BWA is fast [[li2013aligningb]].", "li2013aligning"));
    }
}
