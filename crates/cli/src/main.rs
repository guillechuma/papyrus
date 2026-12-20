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
//! papyrus-cli notes                         rewrite every note
//! papyrus-cli bib [key…]                    BibTeX for the given papers, or all
//! ```
//! The library is `$PAPYRUS_HOME` or `~/Papyrus`.

use anyhow::{Result, bail};
use papyrus_core::{Library, Status, default_root};

fn usage() -> ! {
    eprintln!("usage: papyrus-cli <add|list|show|search|ask|tags|retry|notes|bib> [args]\nlibrary: {}", default_root().display());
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
    let lib = Library::open(default_root())?;
    match cmd.as_str() {
        "add" => {
            for input in rest {
                let (id, dup) = lib.add(input)?;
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
            println!("{}", papyrus_core::note::note(&p, &lib.db.links_of(p.id)?));
        }
        "search" => {
            for id in lib.db.search(&rest.join(" "), 20)? {
                let p = lib.db.paper(id)?;
                println!("{:<28} {}", p.key, p.display_title());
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
        _ => usage(),
    }
    Ok(())
}
