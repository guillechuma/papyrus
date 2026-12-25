//! Finding a paper from what the person typed: a DOI, an arXiv id, a URL or a local PDF.
//! Metadata comes from Crossref (or arXiv); full text from open-access sources only:
//! Unpaywall, arXiv, bioRxiv/medRxiv, Europe PMC (PDF, else its JATS full text).

use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

const UA: &str = concat!("Papyrus/", env!("CARGO_PKG_VERSION"), " (paper summarizer; open-access lookups)");
const MAX_PDF: u64 = 200 * 1024 * 1024;

/// What the person asked to add.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Doi(String),
    Arxiv(String),
    PdfFile(PathBuf),
    PdfUrl(String),
}

impl Input {
    pub fn describe(&self) -> String {
        match self {
            Input::Doi(d) => format!("doi:{d}"),
            Input::Arxiv(a) => format!("arXiv:{a}"),
            Input::PdfFile(p) => p.display().to_string(),
            Input::PdfUrl(u) => u.clone(),
        }
    }
}

/// Find a DOI inside any text (a URL, a reference, a page of a PDF).
pub fn find_doi(s: &str) -> Option<String> {
    let lower_idx = s.find("10.")?;
    // Try every "10." occurrence: the first may be a version number.
    let mut from = lower_idx;
    loop {
        let rest = &s[from..];
        if let Some(d) = doi_at(rest) {
            return Some(d);
        }
        let next = rest[3..].find("10.")?;
        from += 3 + next;
    }
}

fn doi_at(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut i = 3;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i - 3 < 4 || i - 3 > 9 || b.get(i) != Some(&b'/') {
        return None;
    }
    i += 1;
    let start_suffix = i;
    while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'"' | b'<' | b'>' | b'{' | b'}' | b'|' | b'\\' | b'^' | b'`') {
        i += 1;
    }
    let mut doi = &s[..i];
    // A Markdown link's words end here, and its address begins.
    if let Some((words, _)) = doi.split_once("](") {
        doi = words;
    }
    // Trailing punctuation belongs to the sentence, not the DOI.
    while doi.len() > start_suffix && doi.ends_with(['.', ',', ';', ')', ']', '\'']) {
        // Keep a closing parenthesis that closes one opened inside the DOI.
        if doi.ends_with(')') && doi.matches('(').count() >= doi.matches(')').count() {
            break;
        }
        doi = &doi[..doi.len() - 1];
    }
    if doi.len() <= start_suffix {
        return None;
    }
    Some(doi.to_string())
}

/// The DOI in what a person pastes: the text, or a link to one of the paper's pages, which goes on
/// after it (`/full`, `v1.full.pdf`, `?utm_source=…`, `#abstract`).
pub fn pasted_doi(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let link = lower.contains("://") || lower.starts_with("www.") || lower.starts_with("doi.org/") || lower.starts_with("dx.doi.org/");
    let doi = if link { s.split(['?', '#', '&']).find_map(|part| find_doi(&percent_decode(part))) } else { find_doi(s) }?;
    let mut doi = doi.as_str();
    const PAGES: &[&str] = &[
        "/full", "/full.pdf", "/fulltext", "/full-text", "/pdf", "/epdf", "/pdfdirect", "/html", "/abstract", "/meta", "/summary", "/references", "/", ".pdf+html", ".pdf", ".full", ".full-text", ".abstract",
    ];
    while let Some(cut) = PAGES.iter().find_map(|p| {
        let at = doi.len().checked_sub(p.len()).filter(|at| doi.is_char_boundary(*at))?;
        doi[at..].eq_ignore_ascii_case(p).then_some(at)
    }) {
        doi = &doi[..cut];
    }
    // bioRxiv and medRxiv put the version after the DOI.
    if (doi.starts_with("10.1101/") || doi.starts_with("10.64898/"))
        && let Some((base, version)) = doi.rsplit_once('v')
        && !version.is_empty()
        && version.bytes().all(|c| c.is_ascii_digit())
        && base.ends_with(|c: char| c.is_ascii_digit())
    {
        doi = base;
    }
    // What was cut may have been all there was after the slash.
    find_doi(doi)
}

/// An arXiv identifier from `2301.01234`, `arXiv:2301.01234v2`, an abs/pdf URL or an arXiv DOI.
pub fn find_arxiv(s: &str) -> Option<String> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let tail = if let Some(i) = lower.find("arxiv.org/abs/").or_else(|| lower.find("arxiv.org/pdf/")) {
        &s[i + 14..]
    } else if let Some(i) = lower.find("arxiv.") {
        &s[i + 6..]
    } else if let Some(stripped) = lower.strip_prefix("arxiv:") {
        &s[s.len() - stripped.len()..]
    } else {
        s
    };
    let id: String = tail.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '/' || *c == '-').collect();
    let id = id.trim_end_matches(".pdf").trim_end_matches('/');
    // New-style ids: YYMM.NNNNN with an optional version.
    let (num, _ver) = id.split_once('v').map_or((id, ""), |(a, b)| (a, b));
    let ok = num.len() >= 9 && num.as_bytes()[4] == b'.' && num[..4].bytes().all(|c| c.is_ascii_digit()) && num[5..].bytes().all(|c| c.is_ascii_digit());
    if ok { Some(num.to_string()) } else { None }
}

/// The arXiv id stamped on the margin of a PDF's first page, `arXiv:1706.03762v7 [cs.CL] 2 Aug
/// 2023`: a paper cited there has no subject in brackets.
pub fn arxiv_stamp(page: &str) -> Option<String> {
    page.match_indices("arXiv:").find_map(|(i, _)| {
        let mut words = page[i..].split_whitespace();
        let id = find_arxiv(words.next()?)?;
        words.next()?.starts_with('[').then_some(id)
    })
}

/// Whether a DOI is a preprint server's. Cold Spring Harbor's journals share bioRxiv's older
/// prefix, but their DOIs go on with a letter.
pub fn is_preprint(doi: &str) -> bool {
    let d = doi.to_ascii_lowercase();
    ["10.48550/", "10.64898/", "10.21203/rs.", "10.20944/preprints", "10.26434/chemrxiv", "10.31234/", "10.31219/"].iter().any(|p| d.starts_with(p))
        || d.strip_prefix("10.1101/").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
}

/// What a link that has no DOI in it calls its paper.
#[derive(Debug, PartialEq)]
enum LinkId {
    Pubmed(String),
    Pmc(String),
    /// Elsevier's number (Cell, The Lancet, ScienceDirect).
    Pii(String),
}

fn link_id(link: &str) -> Option<LinkId> {
    let link = percent_decode(link.split(['?', '#']).next()?);
    let mut parts = link.split("://").last()?.split('/');
    let host = parts.next()?.to_ascii_lowercase();
    let parts: Vec<&str> = parts.collect();
    let digits = |s: &&&str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if host.ends_with("ncbi.nlm.nih.gov") || host.ends_with("europepmc.org") {
        let pmc = parts.iter().find(|s| s.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("pmc")) && digits(&&&s[3..]));
        if let Some(id) = pmc {
            return Some(LinkId::Pmc(id.to_ascii_uppercase()));
        }
        let pubmed = host.starts_with("pubmed.") || parts.iter().any(|s| s.eq_ignore_ascii_case("pubmed") || s.eq_ignore_ascii_case("med"));
        return parts.iter().find(digits).filter(|_| pubmed).map(|id| LinkId::Pubmed(id.to_string()));
    }
    if ["sciencedirect.com", "cell.com", "thelancet.com"].iter().any(|h| host.ends_with(h)) {
        return parts.iter().find_map(|s| {
            let id: String = s.chars().filter(|c| !matches!(c, '-' | '(' | ')')).collect();
            (id.len() == 17 && id.starts_with('S') && id[1..].bytes().all(|c| c.is_ascii_digit() || c == b'X')).then_some(LinkId::Pii(id))
        });
    }
    None
}

/// The DOI a publisher's page gives in its `<meta>` tags, as it does for Google Scholar.
fn page_doi(html: &str) -> Option<String> {
    let tags: Vec<String> = html.split("<meta").skip(1).filter_map(|t| Some(t.split_once('>')?.0.replace('\'', "\""))).collect();
    ["citation_doi", "prism.doi", "dc.identifier"].iter().find_map(|name| {
        tags.iter().filter(|t| t.to_ascii_lowercase().contains(&format!("=\"{name}"))).find_map(|t| find_doi(t))
    })
}

/// The DOI of the paper a link leads to, for one that has none in it: what to add instead of the
/// link. Anything else, and a link that doesn't say, comes back as it is.
pub fn resolve_link(input: &str) -> String {
    match parse_input(input) {
        Ok(Input::PdfUrl(u)) => Fetcher::quick().link_doi(&u).unwrap_or_else(|| input.to_string()),
        _ => input.to_string(),
    }
}

/// Read what the person typed or dropped.
pub fn parse_input(raw: &str) -> Result<Input> {
    let s = raw.trim().trim_matches('"').trim_matches('\'');
    if s.is_empty() {
        bail!("Paste a DOI, an arXiv id, a link or a PDF path");
    }
    let decoded;
    let path = match s.strip_prefix("file://") {
        Some(rest) => {
            decoded = percent_decode(rest);
            decoded.as_str()
        }
        None => s,
    };
    let expanded = if let Some(rest) = path.strip_prefix("~/") { std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)) } else { Some(PathBuf::from(path)) };
    if let Some(p) = expanded.filter(|p| p.is_file()) {
        return Ok(Input::PdfFile(p));
    }
    let lower = s.to_ascii_lowercase();
    if lower.contains("arxiv") || (find_arxiv(s).is_some() && !s.contains('/')) {
        if let Some(id) = find_arxiv(s) {
            return Ok(Input::Arxiv(id));
        }
    }
    if let Some(doi) = pasted_doi(s) {
        if doi.to_ascii_lowercase().starts_with("10.48550/arxiv.") {
            if let Some(id) = find_arxiv(&doi) {
                return Ok(Input::Arxiv(id));
            }
        }
        return Ok(Input::Doi(doi));
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(Input::PdfUrl(s.to_string()));
    }
    if lower.ends_with(".pdf") {
        bail!("No such file: {s}");
    }
    bail!("Couldn't read “{s}” as a DOI, arXiv id, link or PDF path")
}

/// What was typed in the box that adds papers.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    /// DOIs, arXiv ids, links and PDF paths, each to add as it is.
    Add(Vec<String>),
    /// Words of a title, or an author: a paper to look for.
    Find(String),
}

/// Tell papers given outright (several at once, on lines or between spaces) from words to look
/// one up by.
pub fn typed(text: &str) -> Typed {
    let known = |s: &str| parse_input(s).is_ok();
    // A link or path that can't be read is still one: adding it says what is wrong.
    let meant = |s: &str| known(s) || s.contains("://") || s.starts_with(['/', '~']) || s.to_ascii_lowercase().ends_with(".pdf");
    let mut add = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.iter().all(|w| known(w)) {
            add.extend(words.into_iter().map(String::from));
        } else if meant(line) {
            // A path with spaces, or a reference with its DOI in it.
            add.push(line.to_string());
        } else {
            return Typed::Find(text.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    Typed::Add(add)
}

/// Letters and digits only, in lower case, to compare titles by.
pub fn plain_title(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

/// Put what was asked for first: the very title, then papers with every word in their title or
/// authors, then the rest, each as the services ranked them. Of several papers with that very
/// title, the most cited comes first. One entry for each paper, published or preprint.
fn rank(query: &str, found: Vec<Found>, max: usize) -> Vec<Found> {
    let want = plain_title(query);
    let words: Vec<&str> = want.split(' ').collect();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(u8, Found)> = found
        .into_iter()
        .filter(|f| !f.title.is_empty())
        .filter(|f| {
            let first = plain_title(f.authors.split(',').next().unwrap_or_default());
            let new = seen.insert(f.ident.to_lowercase());
            seen.insert(format!("{} by {first}", plain_title(&f.title))) && new
        })
        .map(|f| {
            let title = plain_title(&f.title);
            let all = format!("{title} {}", plain_title(&f.authors));
            let has: std::collections::HashSet<&str> = all.split(' ').collect();
            let tier = if title == want { 0 } else if words.iter().all(|w| has.contains(w)) { 1 } else { 2 };
            (tier, f)
        })
        .collect();
    out.sort_by_key(|(tier, f)| (*tier, std::cmp::Reverse(if *tier == 0 { f.cited } else { 0 })));
    out.truncate(max);
    out.into_iter().map(|(_, f)| f).collect()
}

/// Bibliographic details.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub doi: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: Option<String>,
    pub abstract_: Option<String>,
    pub url: Option<String>,
    /// The reference list, when the source has one (Crossref often does, arXiv never).
    pub references: Option<Vec<crate::model::Reference>>,
}

/// One citation in Crossref's `reference` list, as text.
fn crossref_reference(r: &Value) -> crate::model::Reference {
    let doi = json_str(&r["DOI"]).map(|d| d.trim().to_ascii_lowercase());
    let text = json_str(&r["unstructured"]).map(|t| strip_tags(&t)).unwrap_or_else(|| {
        let mut parts = Vec::new();
        if let Some(a) = json_str(&r["author"]) {
            parts.push(a);
        }
        if let Some(y) = json_str(&r["year"]) {
            parts.push(format!("({y})"));
        }
        if let Some(t) = json_str(&r["article-title"]).or_else(|| json_str(&r["volume-title"])) {
            parts.push(format!("{t}."));
        }
        if let Some(j) = json_str(&r["journal-title"]) {
            parts.push(j);
        }
        parts.join(" ")
    });
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace(" .", ".").replace(" ,", ",");
    // Printed citations often end with their DOI, which is shown on its own.
    if let Some(d) = &doi {
        let lower = text.to_ascii_lowercase();
        if let Some(i) = lower.rfind(d.as_str()) {
            text = text[..i].trim_end_matches([' ', '.', ',', ':', '-']).trim_end_matches("doi").trim_end_matches(['.', ':', ' ']).to_string();
        }
    }
    let text = if text.trim().is_empty() { doi.clone().unwrap_or_default() } else { text };
    crate::model::Reference { doi, text, in_library: None }
}

/// One `<entry>` of an arXiv Atom feed.
fn arxiv_entry(entry: &str) -> Option<(String, Meta, String)> {
    let field = |tag: &str| -> Option<String> {
        let a = entry.find(&format!("<{tag}"))?;
        let a = a + entry[a..].find('>')? + 1;
        let b = a + entry[a..].find(&format!("</{tag}>"))?;
        Some(strip_tags(&entry[a..b]).split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let id = find_arxiv(&field("id")?)?;
    let authors = entry.split("<author>").skip(1).filter_map(|a| a.split("<name>").nth(1)?.split("</name>").next().map(|n| n.trim().to_string())).collect();
    let published = field("published").unwrap_or_default();
    let year = published.get(..4).and_then(|y| y.parse().ok());
    let meta = Meta {
        doi: Some(field("arxiv:doi").unwrap_or_else(|| format!("10.48550/arXiv.{id}"))),
        title: field("title").unwrap_or_default(),
        authors,
        year,
        venue: Some(field("arxiv:journal_ref").unwrap_or_else(|| "arXiv".into())),
        abstract_: field("summary"),
        url: Some(format!("https://arxiv.org/abs/{id}")),
        references: None,
    };
    Some((id, meta, published.get(..10).unwrap_or("").to_string()))
}

/// A paper a search found: what to add it by, and what to show.
#[derive(Clone, Debug)]
pub struct Found {
    /// A DOI, or `arXiv:<id>`.
    pub ident: String,
    pub title: String,
    pub authors: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub source: String,
    pub abstract_: String,
    pub url: String,
    /// How often it is cited, where the service says.
    pub cited: u64,
}

/// Full text found for a paper.
pub enum FullText {
    Pdf { bytes: Vec<u8>, source: String, url: String },
    /// Text only (JATS XML turned into Markdown), when no PDF could be downloaded.
    Text { markdown: String, source: String, url: String },
}

pub struct Fetcher {
    agent: ureq::Agent,
    /// Unpaywall asks callers for a contact address; without one it is skipped.
    email: Option<String>,
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// JATS XML (PMC, bioRxiv) as rough Markdown: section titles become headings, paragraphs
/// paragraphs; references and tables' markup dropped.
pub fn jats_to_markdown(xml: &str) -> String {
    let mut out = String::new();
    let take = |tag: &str, s: &str| -> Option<(usize, usize)> {
        let open = s.find(&format!("<{tag}"))?;
        let body = open + s[open..].find('>')? + 1;
        let close = body + s[body..].find(&format!("</{tag}>"))?;
        Some((body, close))
    };
    if let Some((a, b)) = take("article-title", xml) {
        out.push_str(&format!("# {}\n\n", strip_tags(&xml[a..b])));
    }
    if let Some((a, b)) = take("abstract", xml) {
        out.push_str(&format!("## Abstract\n\n{}\n\n", strip_tags(&xml[a..b])));
    }
    let body = take("body", xml).map_or("", |(a, b)| &xml[a..b]);
    // Walk titles and paragraphs in order.
    let mut i = 0;
    while i < body.len() {
        let next_title = body[i..].find("<title").map(|x| x + i);
        let next_p = body[i..].find("<p").map(|x| x + i).filter(|&x| body[x + 2..].starts_with(['>', ' ']));
        let (tag, at) = match (next_title, next_p) {
            (Some(t), Some(p)) if t < p => ("title", t),
            (_, Some(p)) => ("p", p),
            (Some(t), None) => ("title", t),
            (None, None) => break,
        };
        let Some((a, b)) = take(tag, &body[at..]) else { break };
        let text = strip_tags(&body[at + a..at + b]);
        if !text.is_empty() {
            if tag == "title" {
                out.push_str(&format!("## {text}\n\n"));
            } else {
                out.push_str(&text);
                out.push_str("\n\n");
            }
        }
        i = at + b;
    }
    out
}

/// An OpenAlex work with a DOI.
fn openalex_found(w: &Value) -> Option<Found> {
    let doi = find_doi(&json_str(&w["doi"])?)?;
    // An arXiv paper is added by its id, so that arXiv's own PDF is fetched.
    let ident = match find_arxiv(&doi).filter(|_| doi.to_ascii_lowercase().starts_with("10.48550/arxiv.")) {
        Some(id) => format!("arXiv:{id}"),
        None => doi.clone(),
    };
    let authors: Vec<String> = w["authorships"].as_array().into_iter().flatten().filter_map(|a| json_str(&a["author"]["display_name"])).collect();
    let source = json_str(&w["primary_location"]["source"]["display_name"]).map(|s| if s.starts_with("arXiv") { "arXiv".into() } else { s });
    Some(Found {
        ident,
        title: strip_tags(&json_str(&w["display_name"])?).trim_end_matches('.').to_string(),
        authors: authors.join(", "),
        date: json_str(&w["publication_date"]).unwrap_or_default(),
        source: source.unwrap_or_default(),
        abstract_: String::new(),
        url: format!("https://doi.org/{doi}"),
        cited: w["cited_by_count"].as_u64().unwrap_or(0),
    })
}

fn json_str(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

impl Fetcher {
    pub fn new(email: Option<String>) -> Fetcher {
        let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).user_agent(UA).build();
        Fetcher { agent: config.into(), email: email.filter(|e| e.contains('@')) }
    }

    /// For a look while the person waits.
    fn quick() -> Fetcher {
        let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(12))).user_agent(UA).build();
        Fetcher { agent: config.into(), email: None }
    }

    /// The DOI of the paper a link leads to. PubMed's and Elsevier's pages turn programs away, but
    /// Europe PMC and Crossref know their numbers; other pages are asked.
    pub fn link_doi(&self, link: &str) -> Option<String> {
        let europepmc = |q: String| self.europepmc_query(&q, "CITED desc", "", 1).ok()?.into_iter().next().map(|f| f.ident);
        let known = match link_id(link) {
            Some(LinkId::Pubmed(id)) => europepmc(format!("EXT_ID:{id} AND SRC:MED")),
            Some(LinkId::Pmc(id)) => europepmc(format!("PMCID:{id}")),
            Some(LinkId::Pii(id)) => self.get_json(&format!("https://api.crossref.org/works?filter=alternative-id:{id}&rows=2&select=DOI")).ok().and_then(|v| match v["message"]["items"].as_array()?.as_slice() {
                [one] => json_str(&one["DOI"]),
                _ => None,
            }),
            None => None,
        };
        known.or_else(|| {
            let mut resp = self.agent.get(link).header("Accept", "text/html,*/*;q=0.5").call().ok()?;
            let mut page = Vec::new();
            resp.body_mut().with_config().limit(MAX_PDF).reader().take(2 << 20).read_to_end(&mut page).ok()?;
            (!page.starts_with(b"%PDF-")).then(|| page_doi(&String::from_utf8_lossy(&page)))?
        })
    }

    /// What is known of the paper with this DOI, from arXiv for its own.
    pub fn meta(&self, doi: &str) -> Result<Meta> {
        match doi.to_ascii_lowercase().strip_prefix("10.48550/arxiv.") {
            Some(id) => self.arxiv_meta(id),
            None => self.crossref(doi),
        }
    }

    fn get_json(&self, url: &str) -> Result<Value> {
        let mut resp = self.agent.get(url).header("Accept", "application/json").call().with_context(|| format!("GET {url}"))?;
        Ok(resp.body_mut().with_config().limit(32 * 1024 * 1024).read_json::<Value>()?)
    }

    fn get_text(&self, url: &str) -> Result<String> {
        let mut resp = self.agent.get(url).call().with_context(|| format!("GET {url}"))?;
        Ok(resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string()?)
    }

    /// Download a URL and keep it only if it really is a PDF (publishers often answer with an
    /// HTML landing page or a bot check).
    pub fn get_pdf(&self, url: &str) -> Result<Vec<u8>> {
        let mut resp = self.agent.get(url).header("Accept", "application/pdf,*/*;q=0.5").call().with_context(|| format!("GET {url}"))?;
        let mut bytes = Vec::new();
        resp.body_mut().with_config().limit(MAX_PDF).reader().take(MAX_PDF).read_to_end(&mut bytes)?;
        let head = &bytes[..bytes.len().min(1024)];
        if !head.windows(5).any(|w| w == b"%PDF-") {
            bail!("{url} did not return a PDF");
        }
        Ok(bytes)
    }

    /// Crossref's record for a DOI.
    pub fn crossref(&self, doi: &str) -> Result<Meta> {
        let v = self.get_json(&format!("https://api.crossref.org/works/{}", urlencode(doi)))?;
        let m = &v["message"];
        let title = m["title"].get(0).and_then(json_str).map(|t| strip_tags(&t)).unwrap_or_default();
        let authors = m["author"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        let given = json_str(&p["given"]).unwrap_or_default();
                        let family = json_str(&p["family"]).or_else(|| json_str(&p["name"]))?;
                        Some(if given.is_empty() { family } else { format!("{given} {family}") })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let year = ["published-print", "published-online", "issued", "created"]
            .iter()
            .find_map(|k| m[k]["date-parts"].get(0).and_then(|d| d.get(0)).and_then(Value::as_i64))
            .map(|y| y as i32);
        let venue = m["container-title"].get(0).and_then(json_str).or_else(|| json_str(&m["publisher"]).filter(|_| m["type"] == "posted-content"));
        let abstract_ = json_str(&m["abstract"]).map(|a| strip_tags(&a).trim_start_matches("Abstract").trim().to_string());
        let references = m["reference"].as_array().map(|a| a.iter().map(crossref_reference).collect());
        Ok(Meta { doi: Some(doi.to_string()), title, authors, year, venue, abstract_, url: json_str(&m["URL"]), references })
    }

    /// arXiv's Atom record.
    pub fn arxiv_meta(&self, id: &str) -> Result<Meta> {
        let xml = self.get_text(&format!("https://export.arxiv.org/api/query?id_list={id}"))?;
        let entry = xml.split("<entry>").nth(1).ok_or_else(|| anyhow!("arXiv has no record for {id}"))?;
        let (_, mut meta, _) = arxiv_entry(entry).ok_or_else(|| anyhow!("arXiv's record for {id} is incomplete"))?;
        meta.url = Some(format!("https://arxiv.org/abs/{id}"));
        Ok(meta)
    }

    /// Papers by title or author, the likeliest first, whatever their age.
    pub fn find(&self, query: &str, max: usize) -> Result<Vec<Found>> {
        anyhow::ensure!(!plain_title(query).is_empty(), "Type a title, or some words of it");
        // OpenAlex ranks titles best and covers nearly everything; arXiv also knows authors.
        let (open, arxiv) = std::thread::scope(|s| {
            let arxiv = s.spawn(|| self.arxiv_query(query, "relevance", max));
            let open = self.find_openalex(query, max).or_else(|_| self.find_europepmc(query, max));
            (open, arxiv.join().unwrap_or_else(|_| Err(anyhow!("the arXiv search stopped"))))
        });
        let found = match (open, arxiv) {
            (Err(e), Err(_)) => return Err(e.context("Couldn't search for papers")),
            (a, b) => a.unwrap_or_default().into_iter().chain(b.unwrap_or_default()).collect(),
        };
        Ok(rank(query, found, max))
    }

    fn find_openalex(&self, query: &str, max: usize) -> Result<Vec<Found>> {
        let v = self.get_json(&format!(
            "https://api.openalex.org/works?search={}&filter=type:article%7Cconference-paper%7Cpreprint%7Creview%7Cletter%7Creport%7Cbook%7Cbook-chapter%7Cdissertation,has_doi:true&per-page={max}&select=doi,display_name,publication_date,cited_by_count,authorships,primary_location",
            urlencode(&plain_title(query))
        ))?;
        Ok(v["results"].as_array().context("OpenAlex gave no results")?.iter().filter_map(openalex_found).collect())
    }

    /// Europe PMC's most cited papers with these words in their title.
    fn find_europepmc(&self, query: &str, max: usize) -> Result<Vec<Found>> {
        self.europepmc_query(&format!("TITLE:({})", plain_title(query)), "CITED desc", "Journal", max)
    }

    /// The newest arXiv papers matching every word of `query`.
    pub fn search_arxiv(&self, query: &str, max: usize) -> Result<Vec<Found>> {
        self.arxiv_query(query, "submittedDate", max)
    }

    fn arxiv_query(&self, query: &str, sort: &str, max: usize) -> Result<Vec<Found>> {
        let terms: Vec<String> = query.split_whitespace().map(|w| format!("all:{}", urlencode(w.trim_matches('"')))).collect();
        anyhow::ensure!(!terms.is_empty(), "nothing to search for");
        let url = format!("https://export.arxiv.org/api/query?search_query={}&sortBy={sort}&sortOrder=descending&max_results={max}", terms.join("+AND+"));
        let xml = self.get_text(&url)?;
        Ok(xml
            .split("<entry>")
            .skip(1)
            .filter_map(arxiv_entry)
            .map(|(id, m, date)| Found {
                ident: format!("arXiv:{id}"),
                title: m.title,
                authors: m.authors.join(", "),
                date,
                source: "arXiv".into(),
                abstract_: m.abstract_.unwrap_or_default(),
                url: format!("https://arxiv.org/abs/{id}"),
                cited: 0,
            })
            .collect())
    }

    /// The newest Europe PMC records matching `query`: preprints (bioRxiv, medRxiv and others)
    /// with `preprints`, PubMed with `pubmed`.
    pub fn search_europepmc(&self, query: &str, kind: &str, max: usize) -> Result<Vec<Found>> {
        let (src, unnamed) = if kind == "pubmed" { ("SRC:MED", "PubMed") } else { ("SRC:PPR", "Preprint") };
        self.europepmc_query(&format!("({}) AND {src}", query.trim()), "P_PDATE_D desc", unnamed, max)
    }

    /// `unnamed`: what to call the source of a record that doesn't say.
    fn europepmc_query(&self, query: &str, sort: &str, unnamed: &str, max: usize) -> Result<Vec<Found>> {
        let url = format!(
            "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&sort={}&format=json&resultType=core&pageSize={max}",
            urlencode(query),
            urlencode(sort)
        );
        let v = self.get_json(&url)?;
        let empty = Vec::new();
        Ok(v["resultList"]["result"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(|r| {
                let doi = json_str(&r["doi"])?;
                let source = json_str(&r["bookOrReportDetails"]["publisher"]).or_else(|| json_str(&r["journalInfo"]["journal"]["title"])).unwrap_or_else(|| unnamed.into());
                Some(Found {
                    ident: doi.clone(),
                    title: strip_tags(&json_str(&r["title"]).unwrap_or_default()).trim_end_matches('.').to_string(),
                    authors: json_str(&r["authorString"]).unwrap_or_default(),
                    date: json_str(&r["firstPublicationDate"]).unwrap_or_default(),
                    source,
                    abstract_: strip_tags(&json_str(&r["abstractText"]).unwrap_or_default()).trim_start_matches("Abstract").trim_start().to_string(),
                    url: format!("https://doi.org/{doi}"),
                    cited: r["citedByCount"].as_u64().unwrap_or(0),
                })
            })
            .collect())
    }

    /// The papers first posted to bioRxiv in a subject over the last `days` days, newest first,
    /// those with all of `words` in their title or abstract (all of them when it's empty).
    pub fn search_biorxiv_subject(&self, subject: &str, words: &str, days: i64, max: usize) -> Result<Vec<Found>> {
        let now = crate::db::now();
        let (from, to) = (ymd(now - days.max(1) * 86_400), ymd(now));
        let cat = subject.trim().replace(' ', "_");
        let mut out = Vec::new();
        let page_at = |cursor: usize| -> Result<(Vec<Value>, usize)> {
            let v = self.get_json(&format!("https://api.biorxiv.org/details/biorxiv/{from}/{to}/{cursor}?category={}", urlencode(&cat)))?;
            let total = v["messages"][0]["total"].as_str().and_then(|t| t.parse().ok()).or(v["messages"][0]["total"].as_u64().map(|t| t as usize)).unwrap_or(0);
            Ok((v["collection"].as_array().cloned().unwrap_or_default(), total))
        };
        // 30 a page, oldest first, a few seconds each; a busy subject posts a hundred a day. Read
        // the newest twelve pages at most.
        const PAGES: usize = 12;
        let (mut page, total) = page_at(0)?;
        let mut cursor = 0usize;
        if total > PAGES * 30 {
            cursor = total - PAGES * 30;
            page = page_at(cursor)?.0;
        }
        for _ in 0..PAGES {
            if page.is_empty() {
                break;
            }
            cursor += page.len();
            for r in std::mem::take(&mut page) {
                // New papers only, not new versions of older ones.
                if r["version"].as_str() != Some("1") {
                    continue;
                }
                let (Some(doi), Some(title)) = (json_str(&r["doi"]), json_str(&r["title"])) else { continue };
                let abstract_ = json_str(&r["abstract"]).unwrap_or_default();
                if !matches_words(words, &format!("{title} {abstract_}")) {
                    continue;
                }
                out.push(Found {
                    url: format!("https://www.biorxiv.org/content/{doi}v1"),
                    ident: doi,
                    title: strip_tags(&title).trim_end_matches('.').to_string(),
                    authors: json_str(&r["authors"]).unwrap_or_default(),
                    date: json_str(&r["date"]).unwrap_or_default(),
                    source: "bioRxiv".into(),
                    abstract_: strip_tags(&abstract_),
                    cited: 0,
                });
            }
            if cursor >= total {
                break;
            }
            page = page_at(cursor)?.0;
        }
        out.sort_by(|a, b| b.date.cmp(&a.date));
        out.dedup_by(|a, b| a.ident == b.ident);
        out.truncate(max);
        Ok(out)
    }

    /// OpenAlex's open-access PDF links for a DOI, the best first.
    fn openalex_pdfs(&self, doi: &str) -> Result<Vec<String>> {
        let v = self.get_json(&format!("https://api.openalex.org/works/doi:{}", urlencode(doi)))?;
        let mut urls = Vec::new();
        let locs = std::iter::once(&v["best_oa_location"]).chain(v["locations"].as_array().into_iter().flatten());
        for l in locs {
            if let Some(u) = json_str(&l["pdf_url"])
                && !urls.contains(&u)
            {
                urls.push(u);
            }
        }
        Ok(urls)
    }

    /// Semantic Scholar's open-access PDF for a DOI.
    fn semantic_scholar_pdf(&self, doi: &str) -> Result<Vec<String>> {
        let v = self.get_json(&format!("https://api.semanticscholar.org/graph/v1/paper/DOI:{}?fields=openAccessPdf", urlencode(doi)))?;
        Ok(json_str(&v["openAccessPdf"]["url"]).filter(|u| !u.is_empty()).into_iter().collect())
    }

    /// PDF links the publisher registered with Crossref (open journals often give one).
    fn crossref_pdfs(&self, doi: &str) -> Result<Vec<String>> {
        let v = self.get_json(&format!("https://api.crossref.org/works/{}", urlencode(doi)))?;
        Ok(v["message"]["link"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["content-type"].as_str().is_some_and(|t| t.contains("pdf")))
            .filter_map(|l| json_str(&l["URL"]))
            .collect())
    }

    fn try_pdf(&self, name: &str, url: &str, tried: &mut Vec<String>, log: &mut dyn FnMut(&str)) -> Option<FullText> {
        log(&format!("Trying {name}…"));
        match self.get_pdf(url) {
            Ok(bytes) => Some(FullText::Pdf { bytes, source: name.into(), url: url.into() }),
            Err(e) => {
                tried.push(format!("{name}: {e:#}"));
                None
            }
        }
    }

    /// Look for an open-access full text, trying sources in order. Returns the attempts made
    /// when nothing worked so the person can see why.
    pub fn full_text(&self, doi: &str, log: &mut dyn FnMut(&str)) -> std::result::Result<FullText, Vec<String>> {
        let mut tried = Vec::new();
        let lower = doi.to_ascii_lowercase();
        let pdf = |name: &str, url: &str, tried: &mut Vec<String>, log: &mut dyn FnMut(&str)| self.try_pdf(name, url, tried, log);

        if let Some(id) = lower.strip_prefix("10.48550/arxiv.") {
            if let Some(t) = pdf("arxiv", &format!("https://arxiv.org/pdf/{id}"), &mut tried, log) {
                return Ok(t);
            }
        }

        // bioRxiv / medRxiv: their API gives the latest version and its JATS XML.
        let mut rxiv_xml = None;
        // 10.1101 is Cold Spring Harbor's prefix; bioRxiv moved to 10.64898 at the end of 2025.
        if lower.starts_with("10.1101/") || lower.starts_with("10.64898/") {
            for server in ["biorxiv", "medrxiv"] {
                let Ok(v) = self.get_json(&format!("https://api.biorxiv.org/details/{server}/{doi}/na/json")) else { continue };
                let Some(last) = v["collection"].as_array().and_then(|c| c.last()) else { continue };
                let version = last["version"].as_str().unwrap_or("1").to_string();
                rxiv_xml = json_str(&last["jatsxml"]);
                if let Some(t) = pdf(server, &format!("https://www.{server}.org/content/{doi}v{version}.full.pdf"), &mut tried, log) {
                    return Ok(t);
                }
                break;
            }
        }

        if let Some(email) = &self.email {
            log("Asking Unpaywall…");
            match self.get_json(&format!("https://api.unpaywall.org/v2/{}?email={}", urlencode(doi), urlencode(email))) {
                Ok(v) => {
                    let mut urls: Vec<String> = Vec::new();
                    if let Some(u) = json_str(&v["best_oa_location"]["url_for_pdf"]) {
                        urls.push(u);
                    }
                    for loc in v["oa_locations"].as_array().into_iter().flatten() {
                        if let Some(u) = json_str(&loc["url_for_pdf"]) {
                            if !urls.contains(&u) {
                                urls.push(u);
                            }
                        }
                    }
                    if urls.is_empty() && v["is_oa"] == Value::Bool(false) {
                        tried.push("unpaywall: not open access".into());
                    }
                    for u in urls.iter().take(4) {
                        if let Some(t) = pdf("unpaywall", u, &mut tried, log) {
                            return Ok(t);
                        }
                    }
                }
                Err(e) => tried.push(format!("unpaywall: {e:#}")),
            }
        }

        // More open-access copies: OpenAlex (repositories and author pages Unpaywall can miss, no
        // e-mail needed), Semantic Scholar, and the publisher's own PDF links in Crossref.
        let mut tried_urls: Vec<String> = Vec::new();
        for (name, label) in [("openalex", "OpenAlex"), ("semantic scholar", "Semantic Scholar"), ("publisher", "the publisher")] {
            log(&format!("Asking {label}…"));
            let urls = match name {
                "openalex" => self.openalex_pdfs(doi),
                "semantic scholar" => self.semantic_scholar_pdf(doi),
                _ => self.crossref_pdfs(doi),
            };
            match urls {
                Ok(urls) => {
                    let fresh: Vec<String> = urls.into_iter().filter(|u| !tried_urls.contains(u)).take(3).collect();
                    if fresh.is_empty() {
                        tried.push(format!("{name}: no open-access PDF"));
                    }
                    for u in fresh {
                        tried_urls.push(u.clone());
                        if let Some(t) = pdf(name, &u, &mut tried, log) {
                            return Ok(t);
                        }
                    }
                }
                Err(e) => tried.push(format!("{name}: {e:#}")),
            }
        }

        // Europe PMC: an open-access PDF, else its full-text XML.
        log("Asking Europe PMC…");
        let q = format!("https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=DOI:%22{}%22&format=json&resultType=core", urlencode(doi));
        match self.get_json(&q) {
            Ok(v) => {
                if let Some(r) = v["resultList"]["result"].get(0) {
                    let pmcid = json_str(&r["pmcid"]);
                    let oa = r["isOpenAccess"].as_str() == Some("Y");
                    for u in r["fullTextUrlList"]["fullTextUrl"].as_array().into_iter().flatten() {
                        if u["documentStyle"] == "pdf" && matches!(u["availabilityCode"].as_str(), Some("OA") | Some("F")) {
                            if let Some(url) = json_str(&u["url"]) {
                                if let Some(t) = pdf("europepmc", &url, &mut tried, log) {
                                    return Ok(t);
                                }
                            }
                        }
                    }
                    if let (Some(pmcid), true) = (&pmcid, oa) {
                        if let Some(t) = pdf("europepmc", &format!("https://europepmc.org/articles/{pmcid}?pdf=render"), &mut tried, log) {
                            return Ok(t);
                        }
                        log("Reading Europe PMC full text…");
                        let url = format!("https://www.ebi.ac.uk/europepmc/webservices/rest/{pmcid}/fullTextXML");
                        match self.get_text(&url) {
                            Ok(xml) => {
                                let md = jats_to_markdown(&xml);
                                if md.len() > 2000 {
                                    return Ok(FullText::Text { markdown: md, source: "europepmc-xml".into(), url });
                                }
                                tried.push("europepmc: full text too short".into());
                            }
                            Err(e) => tried.push(format!("europepmc xml: {e:#}")),
                        }
                    } else if pmcid.is_none() {
                        tried.push("europepmc: not in PMC".into());
                    }
                } else {
                    tried.push("europepmc: no record".into());
                }
            }
            Err(e) => tried.push(format!("europepmc: {e:#}")),
        }

        if let Some(url) = rxiv_xml {
            log("Reading preprint full text…");
            if let Ok(xml) = self.get_text(&url) {
                let md = jats_to_markdown(&xml);
                if md.len() > 2000 {
                    return Ok(FullText::Text { markdown: md, source: "biorxiv-xml".into(), url });
                }
            }
        }
        Err(tried)
    }
}

/// bioRxiv's subjects, as its API names them.
pub const BIORXIV_SUBJECTS: [&str; 26] = [
    "animal behavior and cognition",
    "biochemistry",
    "bioengineering",
    "bioinformatics",
    "biophysics",
    "cancer biology",
    "cell biology",
    "developmental biology",
    "ecology",
    "epidemiology",
    "evolutionary biology",
    "genetics",
    "genomics",
    "immunology",
    "microbiology",
    "molecular biology",
    "neuroscience",
    "paleontology",
    "pathology",
    "pharmacology and toxicology",
    "physiology",
    "plant biology",
    "scientific communication and education",
    "synthetic biology",
    "systems biology",
    "zoology",
];

/// "cell biology" → "Cell biology".
pub fn subject_label(subject: &str) -> String {
    let mut c = subject.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A subject feed's name, which is also its search: "bioRxiv · Genomics", or
/// "single cell · bioRxiv Genomics" when narrowed by words.
pub fn subject_feed_name(subject: &str, words: &str) -> String {
    let words = words.trim();
    if words.is_empty() { format!("bioRxiv · {}", subject_label(subject)) } else { format!("{words} · bioRxiv {}", subject_label(subject)) }
}

/// The words a subject feed's name narrows it by.
pub fn subject_feed_words(name: &str, subject: &str) -> String {
    name.strip_suffix(&format!(" · bioRxiv {}", subject_label(subject))).unwrap_or("").to_string()
}

/// Whether `text` has every word of `words` (case aside; "quoted phrases" kept whole).
pub fn matches_words(words: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    let mut terms = Vec::new();
    for (i, part) in words.split('"').enumerate() {
        if i % 2 == 1 {
            terms.push(part.trim().to_lowercase());
        } else {
            terms.extend(part.split_whitespace().map(str::to_lowercase));
        }
    }
    terms.iter().filter(|t| !t.is_empty()).all(|t| text.contains(t.as_str()))
}

/// Seconds since 1970 as `YYYY-MM-DD` (UTC).
fn ymd(secs: i64) -> String {
    // Howard Hinnant's days-to-civil.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `%20` → space, for `file://` URIs from drag and drop.
pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_subject_feeds() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_766_275_200), "2025-12-21");
        assert_eq!(ymd(951_782_400), "2000-02-29");
        let name = subject_feed_name("cell biology", "");
        assert_eq!(name, "bioRxiv · Cell biology");
        assert_eq!(subject_feed_words(&name, "cell biology"), "");
        let name = subject_feed_name("genomics", " single cell ");
        assert_eq!(name, "single cell · bioRxiv Genomics");
        assert_eq!(subject_feed_words(&name, "genomics"), "single cell");
        assert!(matches_words("", "anything"));
        assert!(matches_words("Single CELL atlas", "A single-cell? no: a single cell atlas of the gut"));
        assert!(matches_words("\"spatial transcriptomics\" mouse", "Spatial transcriptomics of the mouse brain"));
        assert!(!matches_words("\"spatial transcriptomics\"", "transcriptomics, spatial"));
    }

    #[test]
    fn dropped_file_uris_are_decoded() {
        let dir = std::env::temp_dir().join(format!("papyrus uri {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("my paper.pdf");
        std::fs::write(&f, b"%PDF-1.4").unwrap();
        let uri = format!("file://{}", f.display().to_string().replace(' ', "%20"));
        assert!(matches!(parse_input(&uri), Ok(Input::PdfFile(p)) if p == f));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dois_are_found_in_text_and_urls() {
        assert_eq!(find_doi("https://doi.org/10.1038/s41586-020-2649-2").as_deref(), Some("10.1038/s41586-020-2649-2"));
        assert_eq!(find_doi("see doi:10.1101/2023.01.02.522470.").as_deref(), Some("10.1101/2023.01.02.522470"));
        assert_eq!(find_doi("v10.2 then 10.1016/S0140-6736(20)30183-5, next").as_deref(), Some("10.1016/S0140-6736(20)30183-5"));
        assert_eq!(find_doi("[https://doi.org/10.1038/s41467-026-81255-4](https://doi.org/10.1038/s41467-026-81255-4)").as_deref(), Some("10.1038/s41467-026-81255-4"));
        assert_eq!(find_doi("no doi here"), None);
    }

    #[test]
    fn links_to_a_papers_pages_give_its_doi() {
        for (link, doi) in [
            ("https://www.biorxiv.org/content/10.1101/2023.01.02.522470v1", "10.1101/2023.01.02.522470"),
            ("https://www.biorxiv.org/content/10.1101/2023.01.02.522470v12.full.pdf+html", "10.1101/2023.01.02.522470"),
            ("https://www.biorxiv.org/content/biorxiv/early/2023/01/02/10.1101/2023.01.02.522470v1.full-text", "10.1101/2023.01.02.522470"),
            ("10.1101/2023.01.02.522470v2", "10.1101/2023.01.02.522470"),
            ("https://www.frontiersin.org/articles/10.3389/fgene.2020.00001/full", "10.3389/fgene.2020.00001"),
            ("https://www.tandfonline.com/doi/full/10.1080/01621459.2020.1712345?needAccess=true", "10.1080/01621459.2020.1712345"),
            ("https://onlinelibrary.wiley.com/doi/10.1002/sim.1234#references", "10.1002/sim.1234"),
            ("https://doi.org/10.1038/s41586-020-2649-2&utm_source=x", "10.1038/s41586-020-2649-2"),
            ("https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0000001&type=printable", "10.1371/journal.pone.0000001"),
            ("https://example.org/open?doi=10.1016%2FS0140-6736%2820%2930183-5", "10.1016/S0140-6736(20)30183-5"),
            ("https://iopscience.iop.org/article/10.1088/1361-6560/ab1234/meta", "10.1088/1361-6560/ab1234"),
            ("https://link.springer.com/content/pdf/10.1186/s13059-014-0550-8.pdf", "10.1186/s13059-014-0550-8"),
            // Not a version: another publisher's.
            ("10.1234/conv2", "10.1234/conv2"),
            ("10.1101/gr.123v", "10.1101/gr.123v"),
        ] {
            assert_eq!(parse_input(link).unwrap(), Input::Doi(doi.into()), "{link}");
        }
    }

    #[test]
    fn a_title_is_looked_for_and_an_id_is_added() {
        let add = |v: &[&str]| Typed::Add(v.iter().map(|s| s.to_string()).collect());
        assert_eq!(typed(" 1706.03762 "), add(&["1706.03762"]));
        assert_eq!(typed("10.1186/gb-2014-15-2-r29 arXiv:2312.00752"), add(&["10.1186/gb-2014-15-2-r29", "arXiv:2312.00752"]));
        assert_eq!(typed("10.1186/gb-2014-15-2-r29\nhttps://arxiv.org/abs/2312.00752\n"), add(&["10.1186/gb-2014-15-2-r29", "https://arxiv.org/abs/2312.00752"]));
        let cited = "Law et al. voom. Genome Biol 2014. doi:10.1186/gb-2014-15-2-r29";
        assert_eq!(typed(cited), add(&[cited]));
        assert_eq!(typed("/no/such/my paper.pdf"), add(&["/no/such/my paper.pdf"]));
        for title in ["Attention Is All You Need", "DESeq2", "Is RNA-seq/ATAC-seq integration useful?", "The 2017.5 rule"] {
            assert_eq!(typed(title), Typed::Find(title.into()));
        }
        // A title pasted from a PDF comes on two lines.
        assert_eq!(typed("Attention Is\nAll You Need"), Typed::Find("Attention Is All You Need".into()));
    }

    #[test]
    fn the_title_asked_for_comes_first() {
        let f = |ident: &str, title: &str, authors: &str| Found { ident: ident.into(), title: title.into(), authors: authors.into(), date: String::new(), source: String::new(), abstract_: String::new(), url: String::new(), cited: if ident == "arXiv:1706.03762" { 9 } else { 0 } };
        let found = || vec![
            f("a", "Attention in psychology", "Grace Lindsay"),
            f("c", "Attention is all you need", "Someone Else"),
            f("b", "Attention is all you need in speech separation", "Cem Subakan"),
            f("arXiv:1706.03762", "Attention Is All You Need", "Ashish Vaswani, Noam Shazeer"),
            f("arxiv:1706.03762", "Attention is all you need", "A. Vaswani"),
            f("10.5555/3295222", "Attention is All You Need", "Ashish Vaswani, Noam Shazeer"),
        ];
        let ids = |q: &str| rank(q, found(), 10).into_iter().map(|f| f.ident).collect::<Vec<_>>();
        assert_eq!(ids("attention is all you need."), ["arXiv:1706.03762", "c", "b", "a"]);
        assert_eq!(ids("Vaswani attention"), ["arXiv:1706.03762", "a", "c", "b"]);
    }

    #[test]
    fn an_openalex_work_is_added_by_its_arxiv_id_or_doi() {
        let w = serde_json::json!({"doi": "https://doi.org/10.48550/arxiv.1706.03762", "display_name": "Attention Is All You Need", "publication_date": "2017-06-12",
            "authorships": [{"author": {"display_name": "Ashish Vaswani"}}], "primary_location": {"source": {"display_name": "arXiv (Cornell University)"}}});
        let f = openalex_found(&w).unwrap();
        assert_eq!((f.ident.as_str(), f.source.as_str(), f.authors.as_str()), ("arXiv:1706.03762", "arXiv", "Ashish Vaswani"));
        let f = openalex_found(&serde_json::json!({"doi": "https://doi.org/10.1186/gb-2014-15-2-r29", "display_name": "voom", "primary_location": null})).unwrap();
        assert_eq!(f.ident, "10.1186/gb-2014-15-2-r29");
        assert!(openalex_found(&serde_json::json!({"doi": null, "display_name": "x"})).is_none());
    }

    #[test]
    fn links_without_a_doi_say_which_paper_they_are() {
        let id = |s: &str| Some(s.to_string());
        for (link, want) in [
            ("https://pubmed.ncbi.nlm.nih.gov/25516281/", Some(LinkId::Pubmed(id("25516281").unwrap()))),
            ("https://www.ncbi.nlm.nih.gov/pubmed/25516281?dopt=Abstract", Some(LinkId::Pubmed("25516281".into()))),
            ("https://pmc.ncbi.nlm.nih.gov/articles/PMC4302049/", Some(LinkId::Pmc("PMC4302049".into()))),
            ("https://europepmc.org/article/MED/25516281", Some(LinkId::Pubmed("25516281".into()))),
            ("https://www.cell.com/cell/fulltext/S0092-8674(18)30787-6", Some(LinkId::Pii("S0092867418307876".into()))),
            ("https://www.sciencedirect.com/science/article/pii/S0092867418307876?via%3Dihub", Some(LinkId::Pii("S0092867418307876".into()))),
            ("https://www.nature.com/articles/s41587-026-03213-1", None),
            ("https://www.ncbi.nlm.nih.gov/gene/7157", None),
        ] {
            assert_eq!(link_id(link), want, "{link}");
        }
        assert_eq!(page_doi(r#"<head><meta name="dc.title" content="On 10.1000/other"/><meta name="prism.doi" content="doi:10.1038/s41587-026-03213-1"/></head>"#), id("10.1038/s41587-026-03213-1"));
        assert_eq!(page_doi("<meta content='10.1234/abc.5' name='citation_doi'>"), id("10.1234/abc.5"));
        assert_eq!(page_doi("<p>cites 10.1234/abc.5</p>"), None);
        // Not a link to look up: nothing is asked.
        assert_eq!(resolve_link("10.1038/nature12373"), "10.1038/nature12373");
    }

    #[test]
    fn arxiv_stamps_and_preprints_are_told_apart() {
        assert_eq!(arxiv_stamp("Ba et al. arXiv:1607.06450, 2016.\narXiv:1706.03762v7 [cs.CL] 2 Aug 2023").as_deref(), Some("1706.03762"));
        assert_eq!(arxiv_stamp("arXiv preprint arXiv:1607.06450, 2016. [5] Someone"), None);
        assert!(is_preprint("10.1101/002832") && is_preprint("10.48550/arXiv.1706.03762"));
        assert!(!is_preprint("10.1101/gr.107524.110") && !is_preprint("10.1186/s13059-014-0550-8"));
    }

    #[test]
    fn inputs_are_classified() {
        assert_eq!(parse_input("10.1038/nature12373").unwrap(), Input::Doi("10.1038/nature12373".into()));
        assert_eq!(parse_input("https://arxiv.org/abs/1706.03762v7").unwrap(), Input::Arxiv("1706.03762".into()));
        assert_eq!(parse_input("arXiv:2301.01234").unwrap(), Input::Arxiv("2301.01234".into()));
        assert_eq!(parse_input("10.48550/arXiv.1706.03762").unwrap(), Input::Arxiv("1706.03762".into()));
        assert_eq!(parse_input("https://example.org/paper.pdf").unwrap(), Input::PdfUrl("https://example.org/paper.pdf".into()));
        assert!(parse_input("hello").is_err());
    }

    #[test]
    fn jats_becomes_markdown() {
        let xml = "<article><article-title>On <i>Things</i></article-title><abstract><p>We study things.</p></abstract><body><sec><title>Intro</title><p>Things &amp; stuff.</p></sec></body></article>";
        let md = jats_to_markdown(xml);
        assert!(md.starts_with("# On Things\n"), "{md}");
        assert!(md.contains("## Intro\n\nThings & stuff."), "{md}");
    }
}
