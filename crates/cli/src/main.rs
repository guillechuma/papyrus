//! `papyrus-cli`: the library from a terminal, a script or an agent. `papyrus-cli --help` says
//! what it does, and `papyrus-cli skill` prints the guide for agents.

mod args;
mod edit;
mod out;
mod view;

use anyhow::{Result, anyhow, bail};
use args::{AnswerCmd, Cli, Cmd, CollectionCmd, ComparisonCmd, FeedCmd, HighlightCmd, QueueCmd, TagCmd};
use clap::Parser;
use out::{DONE, FAILED, TYPED_WRONG, fail, not_found, say, say_json};
use papyrus_core::db::norm_tag;
use papyrus_core::homebase::HomeBase;
use papyrus_core::sync::Op;
use papyrus_core::{Library, Paper, ReadState, Status, default_root, expand};
use serde_json::json;
use std::process::ExitCode;

const SKILL: &str = include_str!("../../../skills/papyrus/SKILL.md");

/// What every command works with.
struct Ctx {
    lib: Library,
    json: bool,
    /// The home base in the settings.
    home: Option<HomeBase>,
}

impl Ctx {
    fn paper(&self, key: &str) -> Result<Paper> {
        // A `[[key]]` or `@key` copied from a note or a citation.
        let k = key.trim_start_matches("[[").trim_end_matches("]]").trim_start_matches('@');
        self.lib.db.find_by_any_key(k)?.ok_or_else(|| not_found(format!("No paper has the key {k}: `papyrus-cli search` finds keys")))
    }

    fn papers(&self, keys: &[String]) -> Result<Vec<Paper>> {
        keys.iter().map(|k| self.paper(k)).collect()
    }
}

/// "1 paper", "2 papers".
fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let as_json = cli.json;
    ExitCode::from(run(cli).unwrap_or_else(|e| out::report(&e, as_json)))
}

fn run(cli: Cli) -> Result<u8> {
    match &cli.cmd {
        Cmd::Skill => {
            say(SKILL.trim_end());
            return Ok(DONE);
        }
        Cmd::Serve { port, address } => return serve(*port, *address),
        Cmd::Backup { folder, keep, daily } => return backup(folder, *keep as usize, *daily, cli.json),
        _ => {}
    }
    let lib = Library::open(default_root())?;
    let setting = match &cli.cmd {
        Cmd::Sync { home_base: Some(name) } => name.clone(),
        _ => lib.config.home_base.clone(),
    };
    let home = if setting.trim().is_empty() { None } else { Some(HomeBase::new(&setting)?) };
    let c = Ctx { lib, json: cli.json, home };
    if cli.fresh
        && let Some(h) = &c.home
    {
        for e in &c.lib.sync(h)?.errors {
            eprintln!("  {e}");
        }
    }
    match cli.cmd {
        Cmd::Skill | Cmd::Serve { .. } | Cmd::Backup { .. } => {}
        Cmd::List(f) => view::list(&c, f)?,
        Cmd::Show { keys } => view::show(&c, &keys)?,
        Cmd::Search { words, limit } => view::search(&c, &words.join(" "), limit)?,
        Cmd::Text { key, find: Some(words), limit, .. } => view::find_in_text(&c, key.as_deref(), &words, limit)?,
        Cmd::Text { key, pages, .. } => view::text(&c, &key.unwrap_or_default(), pages)?,
        Cmd::Figures { keys, again } => view::figures(&c, &keys, again)?,
        Cmd::Pdf { key } => view::pdf(&c, &key)?,
        Cmd::Refs { key } => view::refs(&c, &key)?,
        Cmd::Bib { keys } => view::bib(&c, &keys)?,
        Cmd::Status => view::status(&c)?,
        Cmd::Find { words } => view::find(&c, &words.join(" "))?,
        Cmd::Add { inputs, wait } => return edit::add(&c, &inputs, wait),
        Cmd::Read { keys, wait } | Cmd::Retry { keys, wait } => return edit::read(&c, &keys, wait),
        Cmd::Reread { key, model, effort, wait } => return edit::reread(&c, &key, model, effort, wait),
        Cmd::Wait { keys, timeout } => return edit::wait(&c, &keys, timeout),
        Cmd::Queue { cmd } => {
            let op = match cmd {
                None => None,
                Some(QueueCmd::Pause) => Some(Op::Pause { paused: true }),
                Some(QueueCmd::Resume) => Some(Op::Pause { paused: false }),
                Some(QueueCmd::Next { key }) => Some(Op::ReadNext { key: c.paper(&key)?.key }),
                Some(QueueCmd::Stop { key }) => Some(Op::Stop { key: c.paper(&key)?.key }),
            };
            edit::queue(&c, op)?;
        }
        Cmd::Ask { question, follow_up } => edit::ask(&c, &question.join(" "), follow_up)?,
        Cmd::Answers { cmd: None } => view::answers(&c)?,
        Cmd::Answers { cmd: Some(AnswerCmd::Show { number }) } => view::show_answer(&c, number)?,
        Cmd::Answers { cmd: Some(AnswerCmd::Delete { number, yes }) } => {
            let x = view::answer(&c, number)?;
            edit::sure(yes, &format!("the answer to “{}”", x.title()))?;
            edit::delete_answer(&c, &x)?;
        }
        Cmd::Compare { keys, focus, words } => edit::compare(&c, &keys, &focus.unwrap_or_else(|| words.join(" ")))?,
        Cmd::Comparisons { cmd: None } => view::comparisons(&c)?,
        Cmd::Comparisons { cmd: Some(ComparisonCmd::Show { number }) } => view::show_comparison(&c, number)?,
        Cmd::Comparisons { cmd: Some(ComparisonCmd::Delete { number, yes }) } => {
            let x = view::comparison(&c, number)?;
            edit::sure(yes, &format!("the comparison of {}{}", x.papers.join(" and "), if x.focus.is_empty() { String::new() } else { format!(" ({})", x.focus) }))?;
            edit::edit(&c, vec![Op::DeleteComparison { papers: x.papers, focus: x.focus }])?;
        }
        Cmd::Mark { key, state } => {
            let state = ReadState::from(state);
            edit::each(&c, &[key], |key| Op::SetReadState { key, state })?;
        }
        Cmd::Star { keys } => edit::each(&c, &keys, |key| Op::Star { key, on: true })?,
        Cmd::Unstar { keys } => edit::each(&c, &keys, |key| Op::Star { key, on: false })?,
        Cmd::Tags => view::tags(&c)?,
        Cmd::Tag { cmd } => tag(&c, cmd)?,
        Cmd::Collections => view::collections(&c)?,
        Cmd::Collection { cmd } => collection(&c, cmd)?,
        Cmd::Notes { key, append, set } => edit::notes(&c, &key, append, set)?,
        Cmd::Highlight { cmd } => highlight(&c, cmd)?,
        Cmd::Remove { keys, yes } => edit::remove(&c, &keys, yes)?,
        Cmd::Feed { cmd } => feed(&c, cmd.unwrap_or(FeedCmd::List))?,
        Cmd::Import { path } => return import(&c, &path),
        Cmd::Export { file, keys, papers_only } => export(&c, &file, &keys, papers_only)?,
        Cmd::Sync { .. } => return sync(&c),
        Cmd::RewriteNotes => c.lib.write_all_notes()?,
    }
    Ok(DONE)
}

fn tag(c: &Ctx, cmd: TagCmd) -> Result<()> {
    let known = |t: &str| -> Result<String> {
        let t = norm_tag(t);
        if c.lib.db.tag_counts()?.iter().any(|x| x.tag == t) { Ok(t) } else { Err(not_found(format!("No paper has the tag {t}"))) }
    };
    let new = |t: &str| Some(norm_tag(t)).filter(|t| !t.is_empty()).ok_or_else(|| fail(TYPED_WRONG, format!("“{t}” is not a tag")));
    match cmd {
        TagCmd::Add { tag, keys } => {
            let tag = new(&tag)?;
            edit::each(c, &keys, |key| Op::AddTag { key, tag: tag.clone() })
        }
        TagCmd::Remove { tag, keys } => {
            let tag = known(&tag)?;
            edit::each(c, &keys, |key| Op::RemoveTag { key, tag: tag.clone() })
        }
        TagCmd::Rename { from, to } => edit::edit(c, vec![Op::RenameTag { from: known(&from)?, to: new(&to)? }]),
        TagCmd::Delete { tag, yes } => {
            let tag = known(&tag)?;
            edit::sure(yes, &format!("the tag {tag}, from every paper"))?;
            edit::edit(c, vec![Op::DeleteTag { tag }])
        }
    }
}

fn collection(c: &Ctx, cmd: CollectionCmd) -> Result<()> {
    let known = |name: String| -> Result<String> {
        if c.lib.db.collections()?.iter().any(|x| x.name == name) { Ok(name) } else { Err(not_found(format!("No collection is called {name}"))) }
    };
    match cmd {
        CollectionCmd::Create { name } | CollectionCmd::Add { name, .. } | CollectionCmd::Rename { to: name, .. } if name.trim().is_empty() => Err(fail(TYPED_WRONG, "A collection needs a name")),
        CollectionCmd::Create { name } => edit::edit(c, vec![Op::AddCollection { name: name.trim().into() }]),
        CollectionCmd::Add { name, keys } => edit::each(c, &keys, |key| Op::SetInCollection { key, collection: name.trim().into(), inside: true }),
        CollectionCmd::Remove { name, keys } => {
            let name = known(name)?;
            edit::each(c, &keys, |key| Op::SetInCollection { key, collection: name.clone(), inside: false })
        }
        CollectionCmd::Rename { from, to } => edit::edit(c, vec![Op::RenameCollection { from: known(from)?, to: to.trim().into() }]),
        CollectionCmd::Delete { name, yes } => {
            let name = known(name)?;
            edit::sure(yes, &format!("the collection {name}; its papers stay"))?;
            edit::edit(c, vec![Op::DeleteCollection { name }])
        }
    }
}

fn highlight(c: &Ctx, cmd: HighlightCmd) -> Result<()> {
    let known = |id: String| -> Result<String> {
        if c.lib.db.highlight_id(&id)?.is_some() { Ok(id) } else { Err(not_found(format!("No highlight has the id {id}"))) }
    };
    match cmd {
        HighlightCmd::List { key } => view::highlights(c, &key),
        HighlightCmd::Add { key, page, quote, comment } => {
            let p = c.paper(&key)?;
            let text = std::fs::read_to_string(c.lib.text_path(&p.key)).unwrap_or_default();
            let pages = papyrus_core::pages::count(&text);
            if pages > 0 && page > pages {
                return Err(not_found(format!("{} has {}", p.key, count(pages as usize, "page"))));
            }
            let id = c.lib.db.new_uid()?;
            edit::edit(c, vec![Op::AddHighlight { key: p.key, id, page: page as usize - 1, quote, comment, created_at: papyrus_core::db::now() }])
        }
        HighlightCmd::Comment { id, comment } => edit::edit(c, vec![Op::SetHighlightComment { id: known(id)?, comment }]),
        HighlightCmd::Delete { id, yes } => {
            let id = known(id)?;
            edit::sure(yes, "that highlight and its comment")?;
            edit::edit(c, vec![Op::DeleteHighlight { id }])
        }
    }
}

fn feed(c: &Ctx, cmd: FeedCmd) -> Result<()> {
    match cmd {
        FeedCmd::List => view::feeds(c),
        FeedCmd::Add { words } => edit::follow(c, words.join(" ").trim().to_string(), vec!["arxiv".into(), "preprints".into()]),
        FeedCmd::Subject { subject, words } => {
            let subject = subject.join(" ").to_lowercase();
            if !papyrus_core::fetch::BIORXIV_SUBJECTS.contains(&subject.as_str()) {
                return Err(fail(TYPED_WRONG, format!("bioRxiv's subjects are: {}", papyrus_core::fetch::BIORXIV_SUBJECTS.join(", "))));
            }
            edit::follow(c, papyrus_core::fetch::subject_feed_name(&subject, &words.join(" ")), vec![format!("biorxiv:{subject}")])
        }
        FeedCmd::Check => edit::check_feeds(c),
        FeedCmd::Seen => edit::edit(c, vec![Op::MarkFeedsSeen]),
        FeedCmd::Delete { words, yes } => {
            let query = words.join(" ");
            let f = c.lib.db.feed_by_query(&query)?.ok_or_else(|| not_found(format!("No topic is called {query}: see `feed`")))?;
            edit::sure(yes, &format!("the topic “{}” and the papers it found", f.query))?;
            edit::edit(c, vec![Op::DeleteFeed { query: f.query }])
        }
    }
}

/// Take in a folder's PDFs, or a file of papers. With a home base, they go there too. PDFs are
/// read; the papers of a file wait until asked for.
fn import(c: &Ctx, path: &str) -> Result<u8> {
    let path = expand(path);
    if !path.exists() {
        return Err(not_found(format!("There is no {}", path.display())));
    }
    let (line, errors, keys): (String, Vec<String>, Vec<String>);
    if path.is_file() {
        let r = c.lib.import_file(&path)?;
        let ids = [&r.added[..], &r.merged[..]].concat();
        if c.home.is_some() {
            c.lib.send_papers(&ids)?;
        }
        keys = ids.iter().filter_map(|id| c.lib.db.paper(*id).ok()).map(|p| p.key).collect();
        line = r.line();
        if !r.unread.is_empty() {
            eprintln!("Read them with `papyrus-cli read` (all) or `papyrus-cli read <key>…`.");
        }
        errors = r.errors;
    } else if c.home.is_some() {
        let (n, e) = c.lib.send_folder(&path, false)?;
        (line, errors, keys) = (count(n, "new PDF"), e, Vec::new());
    } else {
        let (ids, e) = c.lib.import_folder(&path, false)?;
        for id in &ids {
            let key = c.lib.db.paper(*id)?.key;
            let _ = c.lib.process(*id, &mut |s: Status, msg: &str| eprintln!("  [{key}] {:<15} {msg}", s.label()));
        }
        keys = ids.iter().filter_map(|id| c.lib.db.paper(*id).ok()).map(|p| p.key).collect();
        (line, errors) = (count(ids.len(), "new PDF"), e);
    }
    for e in &errors {
        eprintln!("  skipped {e}");
    }
    if let Some(h) = &c.home {
        let r = c.lib.sync(h).map_err(|e| e.context("Imported here; the home base gets it at the next sync"))?;
        r.rejected.iter().chain(&r.errors).for_each(|e| eprintln!("  {e}"));
    }
    if c.json {
        say_json(&json!({ "done": [line], "papers": keys, "skipped": errors }));
    } else {
        say(line);
    }
    Ok(if errors.is_empty() { DONE } else { FAILED })
}

fn export(c: &Ctx, file: &str, keys: &[String], papers_only: bool) -> Result<()> {
    let ids: Vec<i64> = c.papers(keys)?.iter().map(|p| p.id).collect();
    let mut out = expand(file);
    if out.extension().is_none() {
        out.set_extension(papyrus_core::archive::EXTENSION);
    }
    let r = c.lib.export_archive(if ids.is_empty() { None } else { Some(&ids) }, &out, !papers_only)?;
    if c.json {
        say_json(&json!({ "file": r.path, "papers": r.papers, "pdfs": r.pdfs }));
    } else {
        say(format!("Exported {} ({} with the PDF) to {}", count(r.papers, "paper"), r.pdfs, r.path.display()));
    }
    Ok(())
}

fn sync(c: &Ctx) -> Result<u8> {
    let Some(home) = &c.home else { bail!("No home base is set: put its Tailscale name in Settings (home_base), or pass --home-base NAME") };
    let waiting = c.lib.waiting_for_home()?.len();
    let r = c.lib.sync(home).inspect_err(|_| {
        if waiting > 0 {
            eprintln!("{} to be sent.", if waiting == 1 { "1 edit waits".into() } else { format!("{waiting} edits wait") });
        }
    })?;
    if c.json {
        say_json(&json!({ "sent": r.sent, "received": r.received, "files": r.files, "kept_both": r.kept_both, "refused": r.rejected, "errors": r.errors }));
    } else {
        say(format!("{} with {}", r.line(), home.url()));
        r.kept_both.iter().for_each(|e| say(format!("  {e}")));
        r.rejected.iter().for_each(|e| eprintln!("  not applied: {e}"));
        r.errors.iter().for_each(|e| eprintln!("  {e}"));
    }
    Ok(if r.rejected.is_empty() && r.errors.is_empty() { DONE } else { FAILED })
}

fn serve(port: u16, address: Option<std::net::IpAddr>) -> Result<u8> {
    let root = default_root();
    let config = papyrus_core::Config::read()?;
    let server = papyrus_server::Server::start(papyrus_server::Options { root: root.clone(), address, port, upkeep: true })?;
    eprintln!("Papyrus home base for {}", root.display());
    eprintln!("Reading with {}", config.describe_reader());
    eprintln!("Listening on http://{}", server.addr());
    server.wait();
    Ok(DONE)
}

fn backup(folder: &str, keep: usize, daily: bool, as_json: bool) -> Result<u8> {
    use papyrus_core::backup::{age, back_up};
    let folder = expand(folder);
    if daily && age(&folder).is_some_and(|a| a < std::time::Duration::from_secs(20 * 3600)) {
        if as_json {
            say_json(&json!({ "folder": null }));
        }
        return Ok(DONE);
    }
    let setting = papyrus_core::Config::read()?.home_base;
    if setting.trim().is_empty() {
        return Err(anyhow!("No home base is set: put its Tailscale name in Settings (home_base)"));
    }
    let b = back_up(&HomeBase::new(&setting)?, &folder, keep)?;
    if as_json {
        say_json(&json!({ "folder": b.folder, "papers": b.papers, "files": b.files, "fetched": b.fetched, "bytes": b.bytes, "removed": b.removed }));
        return Ok(DONE);
    }
    say(format!("{}: {}, {}, {} of them new or changed ({:.1} MB fetched)", b.folder.display(), count(b.papers, "paper"), count(b.files, "file"), b.fetched, b.bytes as f64 / 1e6));
    if b.removed > 0 {
        say(format!("removed {} older", b.removed));
    }
    Ok(DONE)
}
