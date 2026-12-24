//! Coming from another reference manager: BibTeX (`.bib`) and RIS (`.ris`) files, as Zotero,
//! Mendeley, EndNote and most others export them.
//!
//! Each entry is added the way a person adding it would: from its PDF when the export points
//! to one on this computer (Zotero's and Mendeley's `file` field, RIS `L1`), otherwise by its
//! arXiv id, DOI or link. Keywords become tags. An entry with none of those is kept with its
//! details, waiting for its PDF.
//!
//! Nothing is read: imported papers are marked "not read yet", and Claude reads one only when
//! the person asks (a large Zotero library would otherwise cost hours of reading at once).

use crate::archive::ImportReport;
use crate::fetch::{find_arxiv, find_doi, pasted_doi};
use crate::library::{Library, citekey};
use crate::model::{Paper, Status};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// One reference, whichever format it came from.
#[derive(Debug, Default, PartialEq)]
pub struct Entry {
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub url: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: Option<String>,
    pub abstract_: Option<String>,
    /// Attached files, as written in the export (possibly relative or `file://`).
    pub files: Vec<String>,
    pub keywords: Vec<String>,
}

/// Whether `path` names a file this module reads.
pub fn is_reference_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["bib", "bibtex", "ris"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn first_year(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(3)).find_map(|i| {
        let w = &s.get(i..i + 4)?;
        (w.bytes().all(|c| c.is_ascii_digit()) && (i == 0 || !b[i - 1].is_ascii_digit()) && b.get(i + 4).is_none_or(|c| !c.is_ascii_digit())).then(|| w.parse().ok()).flatten()
    })
}

/// "Love, Michael I." → "Michael I. Love".
fn person(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match name.split_once(',') {
        Some((family, given)) if !given.trim().is_empty() => format!("{} {}", given.trim(), family.trim()),
        Some((family, _)) => family.trim().to_string(),
        None => name,
    }
}

fn split_keywords(s: &str) -> Vec<String> {
    s.split([',', ';']).map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect()
}

// BibTeX.

/// Every entry of a BibTeX file (`@string`, `@comment` and `@preamble` are skipped), and what is
/// wrong with those that can't be read. One broken entry takes no other with it.
pub fn parse_bibtex(src: &str) -> (Vec<Entry>, Vec<String>) {
    let mut out = Vec::new();
    let mut broken = Vec::new();
    let mut rest = src;
    while let Some(at) = rest.find('@') {
        rest = &rest[at + 1..];
        let kind: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let after = rest[kind.len()..].trim_start();
        let Some(open) = after.chars().next().filter(|c| *c == '{' || *c == '(') else { continue };
        let close = if open == '{' { '}' } else { ')' };
        let body_start = &after[1..];
        // An entry that isn't closed ends where a line starts the next one.
        let until = next_entry(body_start).unwrap_or(body_start.len());
        let Some(len) = balanced(&body_start[..until], open, close) else {
            if !matches!(kind.as_str(), "string" | "comment" | "preamble") {
                let key: String = body_start[..until].chars().take_while(|c| *c != ',' && *c != '\n').take(60).collect();
                broken.push(format!("{}: its brackets or quotes don't close", if key.trim().is_empty() { "an entry" } else { key.trim() }));
            }
            rest = body_start;
            continue;
        };
        let body = &body_start[..len];
        rest = &body_start[len..];
        if matches!(kind.as_str(), "string" | "comment" | "preamble") {
            continue;
        }
        out.push(bib_entry(&bib_fields(body)));
    }
    (out, broken)
}

/// Where the next line that starts an entry (`@article{`) begins.
fn next_entry(s: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(i) = s[at..].find('\n') {
        at += i + 1;
        let line = s[at..].trim_start_matches([' ', '\t', '\r']);
        if let Some(l) = line.strip_prefix('@') {
            let after = l.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if after.len() < l.len() && after.trim_start_matches([' ', '\t']).starts_with(['{', '(']) {
                return Some(at);
            }
        }
    }
    None
}

/// Length of `s` up to the bracket that closes an already-open one.
fn balanced(s: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut quoted = false;
    let mut prev = ' ';
    for (i, c) in s.char_indices() {
        match c {
            '"' if prev != '\\' && depth == 0 => quoted = !quoted,
            c if c == open && !quoted && prev != '\\' => depth += 1,
            c if c == close && !quoted && prev != '\\' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
        prev = c;
    }
    None
}

/// `key, name = {value}, name = "value", name = 2014` → lower-case names and raw values.
fn bib_fields(body: &str) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    // Skip the citation key.
    let Some(comma) = body.find(',') else { return fields };
    let mut s = &body[comma + 1..];
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let Some(eq) = s.find('=') else { break };
        let name = s[..eq].trim().to_ascii_lowercase();
        s = s[eq + 1..].trim_start();
        let mut value = String::new();
        // A value may be pieces joined with `#`.
        loop {
            let (piece, used) = match s.chars().next() {
                Some('{') => match balanced(&s[1..], '{', '}') {
                    Some(n) => (s[1..1 + n].to_string(), n + 2),
                    None => (s[1..].to_string(), s.len()),
                },
                Some('"') => {
                    let mut depth = 0;
                    let mut end = s.len();
                    for (i, c) in s.char_indices().skip(1) {
                        match c {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            '"' if depth == 0 => {
                                end = i;
                                break;
                            }
                            _ => {}
                        }
                    }
                    (s[1..end].to_string(), (end + 1).min(s.len()))
                }
                _ => {
                    let n = s.find([',', '#', '\n']).unwrap_or(s.len());
                    (s[..n].trim().to_string(), n)
                }
            };
            value.push_str(&piece);
            s = s[used..].trim_start();
            match s.strip_prefix('#') {
                Some(r) => s = r.trim_start(),
                None => break,
            }
        }
        if !name.is_empty() {
            fields.push((name, value));
        }
    }
    fields
}

/// The accented letter, precomposed where there is one, else the letter and a combining mark.
fn accent(base: char, mark: char) -> String {
    const TABLE: &[(char, &str, &str)] = &[
        ('\'', "aeiouyAEIOUYcnszCNSZ", "áéíóúýÁÉÍÓÚÝćńśźĆŃŚŹ"),
        ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('"', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
        ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ('~', "anoANO", "ãñõÃÑÕ"),
        ('c', "cCsS", "çÇşŞ"),
        ('v', "cszrnCSZRN", "čšžřňČŠŽŘŇ"),
        ('r', "auAU", "åůÅŮ"),
    ];
    let combining = |m: char| match m {
        '\'' => '\u{301}',
        '`' => '\u{300}',
        '"' => '\u{308}',
        '^' => '\u{302}',
        '~' => '\u{303}',
        '=' => '\u{304}',
        '.' => '\u{307}',
        'c' => '\u{327}',
        'v' => '\u{30c}',
        'u' => '\u{306}',
        'H' => '\u{30b}',
        'r' => '\u{30a}',
        _ => '\u{301}',
    };
    TABLE
        .iter()
        .find(|(m, _, _)| *m == mark)
        .and_then(|(_, from, to)| from.chars().position(|c| c == base).and_then(|i| to.chars().nth(i)))
        .map_or_else(|| format!("{base}{}", combining(mark)), String::from)
}

/// TeX markup out of a value: braces, `\&`-style escapes and accent commands.
fn untex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // An accent waiting for its letter (`\'{e}`, `\c c`).
    let mut mark: Option<char> = None;
    let mut chars = s.chars().peekable();
    let put = |out: &mut String, c: char, mark: &mut Option<char>| match mark.take() {
        Some(m) => out.push_str(&accent(c, m)),
        None => out.push(c),
    };
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {}
            '~' => out.push(' '),
            '\\' => match chars.peek().copied() {
                Some(e @ ('&' | '%' | '_' | '$' | '#' | '{' | '}')) => {
                    out.push(e);
                    chars.next();
                }
                Some(m @ ('"' | '\'' | '`' | '^' | '~' | '=' | '.')) => {
                    chars.next();
                    mark = Some(m);
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    let mut cmd = String::new();
                    while let Some(c) = chars.peek().copied().filter(char::is_ascii_alphabetic) {
                        cmd.push(c);
                        chars.next();
                    }
                    match cmd.as_str() {
                        "ss" => out.push('ß'),
                        "o" => out.push('ø'),
                        "O" => out.push('Ø'),
                        "aa" => out.push('å'),
                        "AA" => out.push('Å'),
                        "ae" => out.push('æ'),
                        "AE" => out.push('Æ'),
                        "l" => out.push('ł'),
                        "L" => out.push('Ł'),
                        "i" => put(&mut out, 'i', &mut mark),
                        "c" | "v" | "u" | "H" | "r" => mark = cmd.chars().next(),
                        // `\textit`, `\emph`, …: the argument stays.
                        _ => {}
                    }
                    // `\c c`: the space only ends the command.
                    if mark.is_some() && chars.peek() == Some(&' ') {
                        chars.next();
                    }
                }
                _ => {}
            },
            c if c.is_whitespace() => {
                mark = None;
                out.push(c);
            }
            c => put(&mut out, c, &mut mark),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bib_entry(fields: &[(String, String)]) -> Entry {
    let get = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).filter(|v| !v.trim().is_empty());
    let text = |n: &str| get(n).map(untex);
    let mut e = Entry {
        title: text("title").unwrap_or_default(),
        year: get("year").or(get("date")).and_then(first_year),
        venue: text("journal").or_else(|| text("journaltitle")).or_else(|| text("booktitle")).or_else(|| text("publisher")),
        abstract_: text("abstract"),
        url: get("url").map(|u| u.trim().to_string()),
        doi: get("doi").and_then(find_doi),
        keywords: get("keywords").map(|k| split_keywords(&untex(k))).unwrap_or_default(),
        ..Entry::default()
    };
    if let Some(a) = get("author") {
        e.authors = split_authors(a).iter().map(|n| person(&untex(n))).filter(|n| !n.is_empty()).collect();
    }
    let arxiv_hint = get("archiveprefix").or(get("eprinttype")).is_some_and(|p| p.eq_ignore_ascii_case("arxiv"))
        || e.venue.as_deref().is_some_and(|v| v.to_ascii_lowercase().contains("arxiv"))
        || e.url.as_deref().is_some_and(|u| u.contains("arxiv.org"));
    if arxiv_hint {
        e.arxiv = [get("eprint"), e.venue.as_deref(), e.url.as_deref()].into_iter().flatten().find_map(find_arxiv);
    }
    if e.doi.is_none() {
        e.doi = e.url.as_deref().and_then(pasted_doi);
    }
    if let Some(f) = get("file") {
        e.files = bib_files(f);
    }
    e
}

/// "A and B and {C and D Lab}": split on top-level ` and `.
fn split_authors(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    let words: Vec<&str> = s.split_whitespace().collect();
    for w in words {
        depth += w.matches('{').count() as i32 - w.matches('}').count() as i32;
        if w.eq_ignore_ascii_case("and") && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
    }
    out.push(cur);
    out.into_iter().filter(|a| !a.trim().is_empty() && !a.eq_ignore_ascii_case("others")).collect()
}

/// Zotero: `Full Text PDF:/path/a.pdf:application/pdf;Snapshot:/path/b.html:text/html`.
/// Mendeley: `:path/a.pdf:pdf`. Better BibTeX and others: a bare path.
fn bib_files(f: &str) -> Vec<String> {
    f.split(';')
        .filter_map(|item| {
            let item = item.trim().replace("\\:", ":").replace("$\\backslash$", "\\");
            let parts: Vec<&str> = item.split(':').collect();
            let path = if parts.len() >= 3 { parts[1..parts.len() - 1].join(":") } else if parts.len() == 2 && parts[0].is_empty() { parts[1].to_string() } else { item.clone() };
            let path = path.trim().to_string();
            path.to_ascii_lowercase().ends_with(".pdf").then_some(path)
        })
        .collect()
}

// RIS.

/// Every record of a RIS file.
pub fn parse_ris(src: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<(String, String)>> = None;
    for line in src.lines() {
        let line = line.trim_start_matches('\u{feff}');
        // "TY  - JOUR": a two-character tag, two spaces, a dash.
        let tag = line.get(..2).filter(|_| line.get(2..5).is_some_and(|s| s.trim_end() == "  -")).map(str::to_ascii_uppercase);
        let value = line.get(5..).unwrap_or("").trim().to_string();
        match tag.as_deref() {
            Some("TY") => cur = Some(Vec::new()),
            Some("ER") => {
                if let Some(f) = cur.take() {
                    out.push(ris_entry(&f));
                }
            }
            Some(t) => {
                if let Some(f) = cur.as_mut() {
                    f.push((t.to_string(), value));
                }
            }
            // A continued line belongs to the last tag.
            None => {
                if let Some((_, v)) = cur.as_mut().and_then(|f| f.last_mut()).filter(|_| !line.trim().is_empty()) {
                    v.push(' ');
                    v.push_str(line.trim());
                }
            }
        }
    }
    if let Some(f) = cur {
        out.push(ris_entry(&f));
    }
    out
}

fn ris_entry(f: &[(String, String)]) -> Entry {
    let all = |tags: &[&str]| f.iter().filter(|(k, v)| tags.contains(&k.as_str()) && !v.is_empty()).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    let one = |tags: &[&str]| tags.iter().find_map(|t| f.iter().find(|(k, v)| k == t && !v.is_empty()).map(|(_, v)| v.clone()));
    let urls = all(&["UR"]);
    let mut e = Entry {
        title: one(&["TI", "T1", "CT"]).unwrap_or_default(),
        authors: all(&["AU", "A1"]).iter().map(|a| person(a)).collect(),
        year: one(&["PY", "Y1", "DA"]).as_deref().and_then(first_year),
        venue: one(&["T2", "JO", "JF", "JA", "BT", "PB"]),
        abstract_: one(&["AB", "N2"]),
        doi: one(&["DO"]).as_deref().and_then(find_doi).or_else(|| urls.iter().find_map(|u| pasted_doi(u))),
        url: urls.first().cloned(),
        keywords: all(&["KW"]).iter().flat_map(|k| split_keywords(k)).collect(),
        files: all(&["L1", "L4"]).into_iter().filter(|p| p.to_ascii_lowercase().ends_with(".pdf")).collect(),
        ..Entry::default()
    };
    if e.venue.as_deref().is_some_and(|v| v.to_ascii_lowercase().contains("arxiv")) || urls.iter().any(|u| u.contains("arxiv.org")) {
        e.arxiv = e.venue.iter().chain(&urls).find_map(|s| find_arxiv(s));
    }
    e
}

/// The first attached PDF that exists on this computer. Relative paths are taken from the
/// export's folder.
fn local_pdf(files: &[String], base: &Path) -> Option<PathBuf> {
    files.iter().find_map(|f| {
        let f = f.strip_prefix("file://").map(crate::fetch::percent_decode).unwrap_or_else(|| f.clone());
        let p = crate::expand(&f);
        let p = if p.is_relative() { base.join(p) } else { p };
        p.is_file().then_some(p)
    })
}

impl Library {
    /// Import a BibTeX or RIS file. New papers wait, unread, until the person asks for them to
    /// be read.
    pub fn import_references(&self, path: &Path) -> Result<ImportReport> {
        let src = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let src = String::from_utf8_lossy(&src);
        let ris = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ris"));
        let (entries, broken) = if ris { (parse_ris(&src), Vec::new()) } else { parse_bibtex(&src) };
        if entries.is_empty() {
            if let Some(b) = broken.first() {
                bail!("No references could be read in {}: {b}", path.display());
            }
            bail!("No references found in {}", path.display());
        }
        let base = path.parent().unwrap_or(Path::new("."));
        let mut report = ImportReport { errors: broken, ..ImportReport::default() };
        for e in &entries {
            let label = if e.title.is_empty() { e.doi.clone().unwrap_or_else(|| "an untitled entry".into()) } else { e.title.clone() };
            match self.import_entry(e, base, &mut report) {
                Ok(()) => {}
                Err(err) => report.errors.push(format!("{label}: {err:#}")),
            }
        }
        for id in report.added.iter().chain(&report.merged) {
            if let Ok(p) = self.db.paper(*id) {
                self.write_note(&p)?;
            }
        }
        Ok(report)
    }

    fn import_entry(&self, e: &Entry, base: &Path, report: &mut ImportReport) -> Result<()> {
        let doi = e.doi.clone().or_else(|| e.arxiv.as_ref().map(|a| format!("10.48550/arXiv.{a}")));
        let pdf = local_pdf(&e.files, base);
        // Already here: add the keywords, and a PDF it was waiting for.
        if let Some(p) = doi.as_deref().map(|d| self.db.find_by_doi(d)).transpose()?.flatten() {
            self.tag(p.id, e)?;
            if let Some(pdf) = pdf.filter(|_| p.pdf.is_none() && matches!(p.status, Status::NeedsPdf | Status::Failed)) {
                self.attach_pdf(p.id, &pdf)?;
                self.db.set_status(p.id, Status::Unread, None)?;
                report.unread.push(p.id);
            }
            report.merged.push(p.id);
            return Ok(());
        }
        let input = match (&pdf, &e.arxiv, &e.doi, &e.url) {
            (Some(p), ..) => Some(p.display().to_string()),
            (None, Some(a), ..) => Some(format!("arXiv:{a}")),
            (None, None, Some(d), _) => Some(d.clone()),
            (None, None, None, Some(u)) if crate::fetch::parse_input(u).is_ok() => Some(u.clone()),
            _ => None,
        };
        let Some(input) = input else {
            // Nothing to fetch it with: keep the details until its PDF is dropped on it.
            if e.title.trim().is_empty() {
                bail!("no title, DOI, link or PDF");
            }
            let key = self.unique_key(&citekey(&e.authors, e.year, &e.title), None)?;
            let p = Paper {
                key,
                title: e.title.clone(),
                authors: e.authors.clone(),
                year: e.year,
                venue: e.venue.clone(),
                abstract_: e.abstract_.clone(),
                url: e.url.clone(),
                source: Some("import".into()),
                status: Status::NeedsPdf,
                status_detail: Some("Imported without a DOI, link or PDF. Drop the PDF here to finish.".into()),
                ..Paper::default()
            };
            let id = self.db.insert(&p)?;
            self.tag(id, e)?;
            report.added.push(id);
            return Ok(());
        };
        let (id, dup) = self.add(&input)?;
        self.tag(id, e)?;
        if dup {
            report.merged.push(id);
            return Ok(());
        }
        // What the export knows fills in what the input alone doesn't say.
        let mut p = self.db.paper(id)?;
        if pdf.is_some() || p.title.is_empty() {
            p.title = if e.title.is_empty() { p.title } else { e.title.clone() };
            if pdf.is_some() {
                p.source = Some("local".into());
            }
        }
        if p.doi.is_none() {
            p.doi = doi;
        }
        if p.authors.is_empty() {
            p.authors = e.authors.clone();
        }
        p.year = p.year.or(e.year);
        p.venue = p.venue.or_else(|| e.venue.clone());
        p.abstract_ = p.abstract_.or_else(|| e.abstract_.clone());
        p.url = p.url.or_else(|| e.url.clone());
        p.status = Status::Unread;
        self.db.update(&p)?;
        // Its real citation key now, not when it is read.
        self.rekey(&mut p)?;
        report.added.push(id);
        report.unread.push(id);
        Ok(())
    }

    fn tag(&self, id: i64, e: &Entry) -> Result<()> {
        for k in &e.keywords {
            self.db.add_tag(id, k, false)?;
        }
        Ok(())
    }

    /// Import any file Papyrus can take in: a `.papyrus` export, BibTeX or RIS.
    pub fn import_file(&self, path: &Path) -> Result<ImportReport> {
        if is_reference_file(path) {
            self.import_references(path)
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(crate::archive::EXTENSION)) {
            self.import_archive(path)
        } else {
            bail!("Papyrus imports .papyrus exports, BibTeX (.bib) and RIS (.ris) files")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zotero_bibtex_reads_well() {
        let bib = r#"
@string{gb = "Genome Biology"}
@article{love_moderated_2014,
	title = {Moderated estimation of fold change and dispersion for {RNA}-seq data with {DESeq2}},
	volume = {15},
	doi = {10.1186/s13059-014-0550-8},
	journal = {Genome Biology},
	author = {Love, Michael I. and Huber, Wolfgang and Anders, Simon},
	year = {2014},
	keywords = {RNA-seq, Differential expression},
	file = {Full Text PDF:/Users/me/Zotero/storage/ABCD/Love et al. - 2014.pdf:application/pdf;Snapshot:/Users/me/Zotero/storage/ABCD/page.html:text/html},
}
@misc{vaswani2017attention,
  title="Attention Is All You Need",
  author="Vaswani, Ashish and Shazeer, Noam and others",
  eprint={1706.03762}, archivePrefix={arXiv},
  year=2017
}
@inproceedings{nunez,
  title = {Caf\'{e} na\"{\i}ve {\AA}ngstr\"om \& co},
  author = {N{\'u}{\~n}ez, Jos{\'e} and {The Consortium}},
  date = {2020-05-01}
}
"#;
        let (e, broken) = parse_bibtex(bib);
        assert_eq!((e.len(), broken.len()), (3, 0));
        assert_eq!(e[0].title, "Moderated estimation of fold change and dispersion for RNA-seq data with DESeq2");
        assert_eq!(e[0].authors, vec!["Michael I. Love", "Wolfgang Huber", "Simon Anders"]);
        assert_eq!(e[0].doi.as_deref(), Some("10.1186/s13059-014-0550-8"));
        assert_eq!(e[0].year, Some(2014));
        assert_eq!(e[0].venue.as_deref(), Some("Genome Biology"));
        assert_eq!(e[0].keywords, vec!["RNA-seq", "Differential expression"]);
        assert_eq!(e[0].files, vec!["/Users/me/Zotero/storage/ABCD/Love et al. - 2014.pdf"]);
        assert_eq!(e[1].arxiv.as_deref(), Some("1706.03762"));
        assert_eq!(e[1].authors, vec!["Ashish Vaswani", "Noam Shazeer"]);
        assert_eq!(e[2].title, "Café naïve Ångström & co");
        assert_eq!(e[2].authors, vec!["José Núñez", "The Consortium"]);
        assert_eq!(e[2].year, Some(2020));
    }

    #[test]
    fn a_broken_entry_takes_no_other_with_it() {
        let bib = r#"
@article{one, title={First}, year={2001}}
@article{two, title={Never {closed}, year={2002}
@article{three, title={Third, by me@home.org}, year={2003}}
@article{four, title="No end quote, year={2004}
}
  @misc {five, title="Fifth", year=2005}
@article{six, title={Last"#;
        let (e, broken) = parse_bibtex(bib);
        let titles: Vec<&str> = e.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["First", "Third, by me@home.org", "Fifth"]);
        assert_eq!(broken.len(), 3, "{broken:?}");
        for (b, key) in broken.iter().zip(["two", "four", "six"]) {
            assert!(b.starts_with(&format!("{key}: ")), "{b}");
        }
    }

    #[test]
    fn ris_reads_well() {
        let ris = "TY  - JOUR\r\nTI  - Moderated estimation of fold change\r\nAU  - Love, Michael I.\r\nAU  - Huber, Wolfgang\r\nPY  - 2014/12/05\r\nT2  - Genome Biology\r\nDO  - 10.1186/s13059-014-0550-8\r\nKW  - RNA-seq\r\nL1  - file:///Users/me/papers/love%202014.pdf\r\nAB  - In comparative high-throughput\r\n  sequencing assays.\r\nER  - \r\n\r\nTY  - JOUR\r\nTI  - Attention\r\nUR  - https://arxiv.org/abs/1706.03762\r\nJO  - arXiv\r\nER  - \r\n";
        let e = parse_ris(ris);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].authors, vec!["Michael I. Love", "Wolfgang Huber"]);
        assert_eq!(e[0].year, Some(2014));
        assert_eq!(e[0].doi.as_deref(), Some("10.1186/s13059-014-0550-8"));
        assert_eq!(e[0].venue.as_deref(), Some("Genome Biology"));
        assert_eq!(e[0].abstract_.as_deref(), Some("In comparative high-throughput sequencing assays."));
        assert_eq!(e[0].files, vec!["file:///Users/me/papers/love%202014.pdf"]);
        assert_eq!(e[1].arxiv.as_deref(), Some("1706.03762"));
    }

    #[test]
    fn local_pdfs_resolve_relative_and_file_urls() {
        let dir = std::env::temp_dir().join(format!("papyrus-bib-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("files/1")).unwrap();
        std::fs::write(dir.join("files/1/a b.pdf"), b"%PDF").unwrap();
        assert_eq!(local_pdf(&["files/1/a b.pdf".into()], &dir), Some(dir.join("files/1/a b.pdf")));
        let url = format!("file://{}", dir.join("files/1/a%20b.pdf").display());
        assert_eq!(local_pdf(&[url], Path::new("/")), Some(dir.join("files/1/a b.pdf")));
        assert_eq!(local_pdf(&["missing.pdf".into()], &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bibtex_file_fills_a_library() {
        use crate::db::Db;
        use crate::library::Config;
        let root = std::env::temp_dir().join(format!("papyrus-bibimport-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["notes", "pdfs", "text", "comparisons", "inbox", ".papyrus"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let lib = Library { db: Db::open(&root.join(".papyrus/library.db")).unwrap(), root: root.clone(), config: Config::default() };
        let have = lib.db.insert(&Paper { key: "love2014moderated".into(), doi: Some("10.1186/s13059-014-0550-8".into()), title: "Moderated".into(), status: Status::Ready, ..Paper::default() }).unwrap();
        let export = root.join("export");
        std::fs::create_dir_all(export.join("files/7")).unwrap();
        std::fs::write(export.join("files/7/paper.pdf"), b"%PDF-1.4 local").unwrap();
        std::fs::write(
            export.join("My Library.bib"),
            r#"@article{a, title={Moderated estimation}, doi={10.1186/s13059-014-0550-8}, keywords={favourite}}
@article{b, title={A paper with a local PDF}, author={Doe, Jane}, year={2021}, doi={10.1234/local}, file={files/7/paper.pdf}}
@book{c, title={An old book with nothing to fetch}, author={Roe, Richard}, year={1950}}
@misc{d, note={nothing at all}}"#,
        )
        .unwrap();
        let r = lib.import_file(&export.join("My Library.bib")).unwrap();
        assert_eq!((r.added.len(), r.merged.len(), r.unread.len(), r.errors.len()), (2, 1, 1, 1), "{:?}", r.errors);
        assert_eq!(r.merged, vec![have]);
        assert!(lib.db.tags_of(have).unwrap().contains(&"favourite".to_string()));
        let local = lib.db.paper(r.unread[0]).unwrap();
        assert_eq!(local.status, Status::Unread, "imports never start a reading");
        assert_eq!((local.title.as_str(), local.doi.as_deref(), local.year), ("A paper with a local PDF", Some("10.1234/local"), Some(2021)));
        assert_eq!(local.authors, vec!["Jane Doe"]);
        assert_eq!(local.key, "doe2021paper");
        assert!(lib.pdf_path(&local).is_some());
        let book = lib.db.find_by_key("roe1950old").unwrap().unwrap();
        assert_eq!(book.status, Status::NeedsPdf);
        let _ = std::fs::remove_dir_all(&root);
    }
}
