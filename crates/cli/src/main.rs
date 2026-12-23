//! `papyrus-cli`: the library from a terminal or a script.
//!
//! ```text
//! papyrus-cli add <doi|arxiv|url|pdf>...   add and process papers
//! papyrus-cli list                          every paper with its status
//! papyrus-cli show <key>                    print a paper's note
//! papyrus-cli search <words>                full-text search
//! papyrus-cli ask <question>                ask the library
//! papyrus-cli tags                          tags by use
//! papyrus-cli retry <key>                   process a paper again
//! papyrus-cli read [key…]                   read imported papers (all unread ones
//!                                           without keys)
//! papyrus-cli notes                         rewrite every note
//! papyrus-cli bib [key…]                    BibTeX for the given papers, or all
//! papyrus-cli reread <key> [model] [effort] read again from the saved text
//! papyrus-cli figures <key>…              find (again) the papers' figures, as PNGs in figures/
//! papyrus-cli mark <key> <to-read|reading|read|none>
//! papyrus-cli refs <key>                    the paper's references (fetched from Crossref)
//! papyrus-cli compare <key> <key>… [-- focus]  compare papers, saved in comparisons/
//! papyrus-cli import <folder>               add every new PDF in a folder
//! papyrus-cli import <file.papyrus>         merge an export into the library
//! papyrus-cli import <file.bib|file.ris>    add the papers of a BibTeX or RIS file
//!                                           (Zotero, Mendeley, EndNote…), with their PDFs
//! papyrus-cli export <file.papyrus> [key…] [--papers-only]
//!                                           export papers (all by default) with their readings;
//!                                           --papers-only leaves out notes, highlights, stars
//!                                           and reading status
//! papyrus-cli feed add <words> | feed check | feed list
//! papyrus-cli feed subject <bioRxiv subject> [-- words]   everything new in a bioRxiv subject
//! papyrus-cli sync [--home-base NAME]       sync with the home base: send this library's edits,
//!                                           take in the home base's changes and files
//! papyrus-cli backup <folder> [--keep N] [--daily]
//!                                           copy the home base's library into a new dated folder
//!                                           in <folder>, and keep the newest N (30); --daily does
//!                                           nothing if there is one from the last 20 hours
//! papyrus-cli serve [--port N] [--address IP]
//!                                           be this library's home base: read papers and
//!                                           answer its devices, on this machine's Tailscale
//!                                           address (or 127.0.0.1 to try it locally)
//! ```
//! The library is `$PAPYRUS_HOME` or `~/Papyrus`. With a home base set (`home_base` in the
//! settings), `add`, `import`, `read`, `retry`, `reread`, `mark`, `feed`, `ask` and `compare` go to the home base,
//! which does the reading; edits wait in the outbox when it can't be reached.

use anyhow::{Result, bail};
use papyrus_core::homebase::HomeBase;
use papyrus_core::sync::Op;
use papyrus_core::{Library, Status, default_root};

fn usage() -> ! {
    eprintln!("usage: papyrus-cli <add|find|list|show|search|ask|tags|retry|notes|bib|reread|mark|refs|compare|import|export|read|feed|sync|backup|serve> [args]\nlibrary: {}", default_root().display());
    std::process::exit(2)
}

fn process(lib: &Library, id: i64) -> Result<()> {
    let key = lib.db.paper(id)?.key;
    let r = lib.process(id, &mut |s: Status, msg: &str| eprintln!("  [{key}] {:<11} {msg}", s.label()));
    if let Err(e) = r {
        eprintln!("  failed: {e:#}");
    }
    let p = lib.db.paper(id)?;
    println!("{} {} — {} [{}]", p.status.label(), p.key, p.display_title(), p.tags.join(", "));
    Ok(())
}

fn by_key(lib: &Library, key: &str) -> Result<papyrus_core::Paper> {
    match lib.db.find_by_key(key)? {
        Some(p) => Ok(p),
        None => bail!("no paper with key {key}"),
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else { usage() };
    let rest = &args[1..];
    if cmd == "serve" {
        return serve(rest);
    }
    if cmd == "backup" {
        return backup(rest);
    }
    let lib = Library::open(default_root())?;
    if cmd == "sync" {
        return sync(&lib, rest);
    }
    if lib.has_home_base() && via_home_base(&lib, cmd, rest)? {
        return Ok(());
    }
    match cmd.as_str() {
        "add" => {
            for input in rest {
                let (id, dup) = lib.add(&papyrus_core::fetch::resolve_link(input))?;
                if dup {
                    println!("already in the library: {}", lib.db.paper(id)?.key);
                    continue;
                }
                process(&lib, id)?;
            }
        }
        "retry" => {
            for key in rest {
                process(&lib, by_key(&lib, key)?.id)?;
            }
        }
        "list" => {
            for p in lib.db.papers()? {
                println!("{:<11} {:<28} {:<5} {}  [{}]", p.status.label(), p.key, p.year.map(|y| y.to_string()).unwrap_or_default(), p.display_title(), p.tags.join(", "));
            }
        }
        "show" => {
            let p = by_key(&lib, rest.first().map(String::as_str).unwrap_or_else(|| usage()))?;
            println!("{}", lib.note_markdown(&p)?);
        }
        "search" => {
            for id in lib.db.search(&rest.join(" "), 20)? {
                let p = lib.db.paper(id)?;
                println!("{:<28} {}", p.key, p.display_title());
            }
        }
        "find" => {
            for f in lib.find(&rest.join(" "))? {
                println!("{:<34} {}  {}", f.ident, f.date.get(..4).unwrap_or("    "), f.title);
            }
        }
        "ask" => println!("{}", lib.ask(&rest.join(" "))?),
        "tags" => {
            for t in lib.db.tag_counts()? {
                println!("{:>4}  {}", t.count, t.tag);
            }
        }
        "notes" => lib.write_all_notes()?,
        "bib" => {
            for p in lib.db.papers()? {
                if rest.is_empty() || rest.contains(&p.key) {
                    println!("{}", p.bibtex());
                }
            }
        }
        "reread" => {
            let p = by_key(&lib, rest.first().map(String::as_str).unwrap_or_else(|| usage()))?;
            let key = p.key.clone();
            let r = lib.reread(p.id, rest.get(1).map(String::as_str), rest.get(2).map(String::as_str), &mut |s: Status, msg: &str| eprintln!("  [{key}] {:<11} {msg}", s.label()));
            if let Err(e) = r {
                eprintln!("  failed: {e:#}");
            }
            let p = lib.db.paper(p.id)?;
            let sm = p.summary.as_ref();
            println!("{} {} — read by {} ({} effort)", p.status.label(), p.key, sm.map_or("?", |s| s.model.as_str()), sm.map_or("?", |s| s.effort.as_str()));
        }
        "figures" => {
            if rest.is_empty() {
                usage();
            }
            for k in rest {
                let p = by_key(&lib, k)?;
                let _ = std::fs::remove_dir_all(lib.figures_dir(&p.key));
                let figs = lib.figures(&p)?;
                println!("{}: {} figures in {}", p.key, figs.len(), lib.figures_dir(&p.key).display());
                for f in figs {
                    let cap: String = f.caption.chars().take(70).collect();
                    println!("  {:<10} p. {:<3} {}x{}  {cap}", f.label, f.page, f.width, f.height);
                }
                lib.write_note(&lib.db.paper(p.id)?)?;
            }
        }
        "mark" => {
            let p = by_key(&lib, rest.first().map(String::as_str).unwrap_or_else(|| usage()))?;
            let state = papyrus_core::ReadState::parse(rest.get(1).map(String::as_str).unwrap_or_else(|| usage()));
            lib.db.set_read_state(p.id, state)?;
            lib.write_note(&lib.db.paper(p.id)?)?;
            println!("{}: {}", p.key, state.label());
        }
        "refs" => {
            let p = by_key(&lib, rest.first().map(String::as_str).unwrap_or_else(|| usage()))?;
            let refs = if lib.db.refs_fetched(p.id)? { lib.db.refs_of(p.id)? } else { lib.fetch_refs(p.id)? };
            for (i, r) in refs.iter().enumerate() {
                let mark = r.in_library.and_then(|id| lib.db.paper(id).ok()).map(|o| format!("  [in library: {}]", o.key)).unwrap_or_default();
                println!("{:>3}. {}{}{mark}", i + 1, r.text, r.doi.as_ref().map(|d| format!(" doi:{d}")).unwrap_or_default());
            }
            if refs.is_empty() {
                println!("No reference list (Crossref has none for this paper).");
            }
        }
        "compare" => {
            let (keys, focus) = match rest.iter().position(|a| a == "--") {
                Some(i) => (&rest[..i], rest[i + 1..].join(" ")),
                None => (rest, String::new()),
            };
            let ids = keys.iter().map(|k| by_key(&lib, k).map(|p| p.id)).collect::<Result<Vec<_>>>()?;
            let (md, path) = lib.compare(&ids, &focus)?;
            println!("{md}\n\nSaved to {}", path.display());
        }
        "import" if rest.first().is_some_and(|f| papyrus_core::expand(f).is_file()) => {
            let r = lib.import_file(&papyrus_core::expand(&rest[0]))?;
            for e in &r.errors {
                eprintln!("  skipped {e}");
            }
            println!("{}", r.line());
            if !r.unread.is_empty() {
                println!("Read them with `papyrus-cli read` (all) or `papyrus-cli read <key>…`.");
            }
        }
        "read" => {
            let ids = if rest.is_empty() {
                lib.db.papers()?.into_iter().rev().filter(|p| p.status == Status::Unread).map(|p| p.id).collect()
            } else {
                rest.iter().map(|k| by_key(&lib, k).map(|p| p.id)).collect::<Result<Vec<_>>>()?
            };
            if ids.is_empty() {
                println!("Every paper has been read.");
            }
            for id in ids {
                process(&lib, id)?;
            }
        }
        "export" => {
            let Some(file) = rest.first() else { usage() };
            let personal = !rest.iter().any(|a| a == "--papers-only");
            let keys: Vec<&String> = rest[1..].iter().filter(|a| !a.starts_with("--")).collect();
            let ids = keys.iter().map(|k| by_key(&lib, k).map(|p| p.id)).collect::<Result<Vec<_>>>()?;
            let mut out = papyrus_core::expand(file);
            if out.extension().is_none() {
                out.set_extension(papyrus_core::archive::EXTENSION);
            }
            let r = lib.export_archive(if ids.is_empty() { None } else { Some(&ids) }, &out, personal)?;
            println!("Exported {} paper{} ({} with the PDF) to {}", r.papers, if r.papers == 1 { "" } else { "s" }, r.pdfs, r.path.display());
        }
        "import" => {
            let dir = papyrus_core::expand(rest.first().map(String::as_str).unwrap_or_else(|| usage()));
            let (ids, errors) = lib.import_folder(&dir, false)?;
            for e in errors {
                eprintln!("  skipped {e}");
            }
            println!("{} new PDFs", ids.len());
            for id in ids {
                process(&lib, id)?;
            }
        }
        "feed" => match rest.first().map(String::as_str) {
            Some("add") => {
                let q = rest[1..].join(" ");
                let id = lib.db.add_feed(&q, &["arxiv".into(), "preprints".into()])?;
                println!("following “{q}” on arXiv and preprint servers");
                println!("{} new papers", lib.check_feeds(Some(id))?);
            }
            Some("subject") => {
                // `feed subject cell biology -- single cell`
                let args = &rest[1..];
                let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
                let subject = args[..split].join(" ").to_lowercase();
                let words = args.get(split + 1..).map(|w| w.join(" ")).unwrap_or_default();
                if !papyrus_core::fetch::BIORXIV_SUBJECTS.contains(&subject.as_str()) {
                    eprintln!("bioRxiv subjects: {}", papyrus_core::fetch::BIORXIV_SUBJECTS.join(", "));
                    std::process::exit(2);
                }
                let name = papyrus_core::fetch::subject_feed_name(&subject, &words);
                let id = lib.db.add_feed(&name, &[format!("biorxiv:{subject}")])?;
                println!("following “{name}”");
                println!("{} new papers", lib.check_feeds(Some(id))?);
            }
            Some("check") => println!("{} new papers", lib.check_feeds(None)?),
            _ => {
                for f in lib.db.feeds()? {
                    println!("{:>3} new  {}  [{}]", f.unseen, f.query, f.sources.join(", "));
                }
                for it in lib.db.feed_items(40)?.into_iter().filter(|i| !i.seen) {
                    println!("  {}  {:<10}  {}  ({})", it.date, it.source, it.title, it.ident);
                }
            }
        },
        _ => usage(),
    }
    Ok(())
}

/// `serve [--port N] [--address IP]`: run until stopped.
fn serve(args: &[String]) -> Result<()> {
    let mut port = papyrus_server::DEFAULT_PORT;
    let mut address = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => port = it.next().and_then(|p| p.parse().ok()).ok_or_else(|| anyhow::anyhow!("--port needs a number"))?,
            "--address" => address = Some(it.next().and_then(|a| a.parse().ok()).ok_or_else(|| anyhow::anyhow!("--address needs an IP address"))?),
            _ => usage(),
        }
    }
    let root = default_root();
    let config = papyrus_core::Config::read()?;
    let server = papyrus_server::Server::start(papyrus_server::Options { root: root.clone(), address, port, upkeep: true })?;
    eprintln!("Papyrus home base for {}", root.display());
    eprintln!("Reading with {}", config.describe_reader());
    eprintln!("Listening on http://{}", server.addr());
    server.wait();
    Ok(())
}

fn home_base(lib: &Library, args: &[String]) -> Result<HomeBase> {
    let setting = match args.iter().position(|a| a == "--home-base") {
        Some(i) => args.get(i + 1).cloned().ok_or_else(|| anyhow::anyhow!("--home-base needs the home base's name"))?,
        None => lib.config.home_base.clone(),
    };
    if setting.trim().is_empty() {
        bail!("No home base is set: put its Tailscale name in Settings (home_base), or pass --home-base NAME");
    }
    HomeBase::new(&setting)
}

/// `backup <folder> [--keep N] [--daily]`.
fn backup(args: &[String]) -> Result<()> {
    use papyrus_core::backup::{age, back_up};
    let (mut folder, mut keep, mut daily) = (None, 30, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--keep" => keep = it.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or_else(|| usage()),
            "--daily" => daily = true,
            a if a.starts_with("--") => usage(),
            a if folder.is_none() => folder = Some(papyrus_core::expand(a)),
            _ => usage(),
        }
    }
    let folder = folder.unwrap_or_else(|| usage());
    if daily && age(&folder).is_some_and(|a| a < std::time::Duration::from_secs(20 * 3600)) {
        return Ok(());
    }
    let setting = papyrus_core::Config::read()?.home_base;
    if setting.trim().is_empty() {
        bail!("No home base is set: put its Tailscale name in Settings (home_base)");
    }
    let b = back_up(&HomeBase::new(&setting)?, &folder, keep)?;
    println!("{}: {} papers, {} files, {} of them new or changed ({:.1} MB fetched)", b.folder.display(), b.papers, b.files, b.fetched, b.bytes as f64 / 1e6);
    if b.removed > 0 {
        println!("removed {} older", b.removed);
    }
    Ok(())
}

/// `sync [--home-base NAME]`.
fn sync(lib: &Library, args: &[String]) -> Result<()> {
    let home = home_base(lib, args)?;
    let waiting = lib.waiting_for_home()?.len();
    match lib.sync(&home) {
        Ok(r) => {
            println!("{} with {}", r.line(), home.url());
            for e in &r.kept_both {
                println!("  {e}");
            }
            for e in &r.rejected {
                eprintln!("  not applied: {e}");
            }
            for e in &r.errors {
                eprintln!("  {e}");
            }
            Ok(())
        }
        Err(e) => {
            if waiting > 0 {
                eprintln!("{waiting} edits wait to be sent.");
            }
            Err(e)
        }
    }
}

/// Commands the home base carries out when there is one. Edits go in the outbox, then a sync
/// sends them; if the home base can't be reached, they wait for the next sync. Returns false
/// for the commands that stay on this device.
fn via_home_base(lib: &Library, cmd: &str, rest: &[String]) -> Result<bool> {
    let home = home_base(lib, &[])?;
    let send_and_sync = |ops: Vec<Op>| -> Result<()> {
        for op in ops {
            lib.send(op)?;
        }
        match lib.sync(&home) {
            Ok(r) => {
                println!("{}", r.line());
                for (input, id, here) in &r.added {
                    let key = id.and_then(|id| lib.db.paper(id).ok()).map(|p| p.key).unwrap_or_default();
                    println!("{}: {input} ({key})", if *here { "already in the library" } else { "added; the home base reads it next" });
                }
                for e in r.kept_both.iter().chain(&r.rejected).chain(&r.errors) {
                    eprintln!("  {e}");
                }
            }
            Err(e) => eprintln!("{e:#}\nSaved; it is sent at the next sync."),
        }
        Ok(())
    };
    match cmd {
        "add" => {
            for input in rest {
                lib.send_input(input)?;
            }
            send_and_sync(Vec::new())?;
        }
        "read" | "retry" => {
            let keys: Vec<String> = if rest.is_empty() {
                lib.db.papers()?.into_iter().filter(|p| p.status == Status::Unread).map(|p| p.key).collect()
            } else {
                rest.iter().map(|k| by_key(lib, k).map(|p| p.key)).collect::<Result<_>>()?
            };
            send_and_sync(vec![Op::Read { keys }])?;
        }
        "reread" => {
            let key = by_key(lib, rest.first().map(String::as_str).unwrap_or_else(|| usage()))?.key;
            send_and_sync(vec![Op::Reread { key, model: rest.get(1).cloned().unwrap_or_default(), effort: rest.get(2).cloned().unwrap_or_default() }])?;
        }
        "mark" => {
            let key = by_key(lib, rest.first().map(String::as_str).unwrap_or_else(|| usage()))?.key;
            let state = papyrus_core::ReadState::parse(rest.get(1).map(String::as_str).unwrap_or_else(|| usage()));
            send_and_sync(vec![Op::SetReadState { key, state }])?;
        }
        "import" => {
            let path = papyrus_core::expand(rest.first().map(String::as_str).unwrap_or_else(|| usage()));
            if path.is_file() {
                let r = lib.import_file(&path)?;
                r.errors.iter().for_each(|e| eprintln!("  skipped {e}"));
                println!("{}", r.line());
                lib.send_papers(&[&r.added[..], &r.merged[..]].concat())?;
            } else {
                let (n, errors) = lib.send_folder(&path, false)?;
                errors.iter().for_each(|e| eprintln!("  skipped {e}"));
                println!("{n} new PDFs");
            }
            send_and_sync(Vec::new())?;
        }
        "feed" => match rest.first().map(String::as_str) {
            Some("add") => send_and_sync(vec![Op::AddFeed { query: rest[1..].join(" ").trim().to_string(), sources: vec!["arxiv".into(), "preprints".into()] }])?,
            Some("check") => send_and_sync(vec![Op::CheckFeeds])?,
            Some("subject") => bail!("Follow a bioRxiv subject in the app, or on the home base itself"),
            _ => return Ok(false),
        },
        "ask" => println!("{}", home.ask(&rest.join(" "))?),
        "compare" => {
            let (keys, focus) = match rest.iter().position(|a| a == "--") {
                Some(i) => (&rest[..i], rest[i + 1..].join(" ")),
                None => (rest, String::new()),
            };
            println!("{}", home.compare(keys, &focus)?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
