//! `.papyrus` files: papers with Claude's readings, the person's notes, PDFs and texts, to
//! move between libraries or share.
//!
//! A zip holding `manifest.json`, one `papers/<key>.json` record per paper, `pdfs/<key>.pdf`
//! and `text/<key>.md`. Records are plain, versioned JSON rather than a copy of the database,
//! so a later Papyrus still reads them and an import merges into a library instead of
//! replacing it. Importing a paper that is already in the library only adds to it.
//!
//! A whole library's export also holds what belongs to no one paper: `library.json` (its
//! collections and followed topics) and `comparisons/*.md`. A Papyrus from before leaves them.

use crate::db::now;
use crate::library::{Library, content_hash};
use crate::model::{Paper, ReadState, Reference, Status, Summary};
use crate::sync::FeedState;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The file extension of an export.
pub const EXTENSION: &str = "papyrus";
const FORMAT: &str = "papyrus-library";
const VERSION: u32 = 1;
const WHOLE: &str = "library.json";

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    exported_at: i64,
    papers: usize,
    /// Whether notes, highlights, stars and reading status are included.
    personal: bool,
    app: String,
}

/// What an export of the whole library holds besides its papers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Whole {
    /// Every collection, the empty ones too.
    collections: Vec<String>,
    topics: Vec<FeedState>,
}

/// One paper as an export holds it, and as the sync sends it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub key: String,
    pub doi: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: Option<String>,
    #[serde(rename = "abstract")]
    pub abstract_: Option<String>,
    pub url: Option<String>,
    pub source: Option<String>,
    pub added_at: i64,
    pub summary: Option<Summary>,
    pub earlier_readings: Vec<Earlier>,
    pub tags: Vec<Tag>,
    pub collections: Vec<String>,
    /// Links this paper makes to others, by key and DOI.
    pub links: Vec<LinkTo>,
    /// The reference list, when it was fetched.
    pub references: Option<Vec<Ref>>,
    pub starred: bool,
    pub read_state: ReadState,
    pub notes: String,
    pub highlights: Vec<Mark>,
    /// Paths inside the export.
    pub pdf: Option<String>,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Earlier {
    pub created_at: i64,
    pub summary: Summary,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tag {
    pub tag: String,
    pub by_claude: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkTo {
    pub key: String,
    pub doi: Option<String>,
    pub relation: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ref {
    pub doi: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// The same on every device; empty in exports made before it existed.
    pub id: String,
    pub page: usize,
    pub quote: String,
    pub comment: String,
    pub created_at: i64,
}

#[derive(Debug)]
pub struct ExportReport {
    pub papers: usize,
    pub pdfs: usize,
    pub path: PathBuf,
}

#[derive(Debug, Default)]
pub struct ImportReport {
    /// Papers new to the library.
    pub added: Vec<i64>,
    /// Papers already in it that the import added to.
    pub merged: Vec<i64>,
    /// Where each paper went: its key in the file, and the paper here.
    pub placed: Vec<(String, i64)>,
    /// Papers that came without a reading: they wait, unread, until the person asks Claude to
    /// read them. An import never starts a reading itself.
    pub unread: Vec<i64>,
    /// Followed topics and comparisons new to the library.
    pub topics: usize,
    pub comparisons: usize,
    /// Questions asked of the library.
    pub answers: usize,
    /// Records that could not be imported, with why.
    pub errors: Vec<String>,
}

impl ImportReport {
    /// "Imported 12 papers (3 already here, merged); 1 to read".
    pub fn line(&self) -> String {
        let n = |n: usize| format!("{n} paper{}", if n == 1 { "" } else { "s" });
        let mut s = format!("Imported {}", n(self.added.len()));
        if !self.merged.is_empty() {
            s.push_str(&format!(", merged {} already here", n(self.merged.len())));
        }
        for (n, one) in [(self.topics, "topic"), (self.comparisons, "comparison"), (self.answers, "answer")] {
            if n > 0 {
                s.push_str(&format!(", {n} {one}{}", if n == 1 { "" } else { "s" }));
            }
        }
        if !self.unread.is_empty() {
            s.push_str(&format!("; {} not read yet", self.unread.len()));
        }
        if !self.errors.is_empty() {
            s.push_str(&format!("; {} could not be imported", self.errors.len()));
        }
        s
    }
}

/// A key safe to use as a file name: letters, digits, `-` and `_`.
fn safe_key(key: &str) -> String {
    let k: String = key.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(80).collect();
    if k.is_empty() { "paper".into() } else { k }
}

impl Library {
    /// Write `ids` (or the whole library, with `None`) to a `.papyrus` file at `out`. With
    /// `personal` false, notes, highlights, stars and reading status are left out, and so are the
    /// whole library's topics, comparisons and empty collections.
    pub fn export_archive(&self, ids: Option<&[i64]>, out: &Path, personal: bool) -> Result<ExportReport> {
        self.export_archive_with(ids, out, personal, &|_| true)
    }

    /// [`Library::export_archive`], leaving out the PDFs that `with_pdf` says aren't needed.
    pub(crate) fn export_archive_with(&self, ids: Option<&[i64]>, out: &Path, personal: bool, with_pdf: &dyn Fn(&Paper) -> bool) -> Result<ExportReport> {
        let all = self.db.papers()?;
        let papers: Vec<&Paper> = match ids {
            None => all.iter().collect(),
            Some(ids) => {
                let want: HashSet<i64> = ids.iter().copied().collect();
                all.iter().filter(|p| want.contains(&p.id)).collect()
            }
        };
        ensure!(!papers.is_empty(), "There are no papers to export");
        let tmp = out.with_extension("papyrus-part");
        let result = self.write_archive(&papers, &tmp, personal, ids.is_none() && personal, with_pdf);
        match result {
            Ok(pdfs) => {
                std::fs::rename(&tmp, out).with_context(|| format!("saving {}", out.display()))?;
                Ok(ExportReport { papers: papers.len(), pdfs, path: out.to_path_buf() })
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    fn write_archive(&self, papers: &[&Paper], path: &Path, personal: bool, whole: bool, with_pdf: &dyn Fn(&Paper) -> bool) -> Result<usize> {
        let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);
        // PDFs are compressed already.
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true);
        let manifest = Manifest { format: FORMAT.into(), version: VERSION, exported_at: now(), papers: papers.len(), personal, app: format!("Papyrus {}", env!("CARGO_PKG_VERSION")) };
        zip.start_file("manifest.json", deflated)?;
        zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        let mut pdfs = 0;
        for p in papers {
            let mut r = self.record(p, personal)?;
            if let Some(src) = self.pdf_path(p).filter(|_| with_pdf(p)) {
                let name = format!("pdfs/{}.pdf", p.key);
                zip.start_file(name.as_str(), stored)?;
                std::io::copy(&mut BufReader::new(File::open(&src).with_context(|| format!("reading {}", src.display()))?), &mut zip)?;
                r.pdf = Some(name);
                pdfs += 1;
            }
            if let Ok(text) = std::fs::read(self.text_path(&p.key)) {
                let name = format!("text/{}.md", p.key);
                zip.start_file(name.as_str(), deflated)?;
                zip.write_all(&text)?;
                r.text = Some(name);
            }
            zip.start_file(format!("papers/{}.json", p.key), deflated)?;
            zip.write_all(&serde_json::to_vec_pretty(&r)?)?;
        }
        if whole {
            let topics = self.db.feeds()?.into_iter().map(|f| Ok(FeedState { items: self.db.items_of_feed(f.id)?, query: f.query, sources: f.sources, checked_at: f.checked_at })).collect::<Result<_>>()?;
            let whole = Whole { collections: self.db.collections()?.into_iter().map(|c| c.name).collect(), topics };
            zip.start_file(WHOLE, deflated)?;
            zip.write_all(&serde_json::to_vec_pretty(&whole)?)?;
            for folder in ["comparisons", "answers"] {
                let dir = self.root.join(folder);
                let files = if dir.is_dir() { std::fs::read_dir(&dir)?.collect::<std::io::Result<Vec<_>>>()? } else { Vec::new() };
                for path in files.iter().map(|f| f.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "md")) {
                    let Some(name) = path.file_name().and_then(|n| n.to_str()).filter(|n| !n.starts_with('.')) else { continue };
                    zip.start_file(format!("{folder}/{name}"), deflated)?;
                    zip.write_all(&std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?)?;
                }
            }
        }
        zip.finish()?.flush()?;
        Ok(pdfs)
    }

    pub(crate) fn record(&self, p: &Paper, personal: bool) -> Result<Record> {
        let links = self
            .db
            .links_of(p.id)?
            .into_iter()
            .filter(|l| l.outgoing)
            .map(|l| LinkTo { doi: l.other_doi, key: l.other_key, relation: l.relation, note: l.note })
            .collect();
        let references = if self.db.refs_fetched(p.id)? { Some(self.db.refs_of(p.id)?.into_iter().map(|r| Ref { doi: r.doi, text: r.text }).collect()) } else { None };
        let mut r = Record {
            key: p.key.clone(),
            doi: p.doi.clone(),
            title: p.title.clone(),
            authors: p.authors.clone(),
            year: p.year,
            venue: p.venue.clone(),
            abstract_: p.abstract_.clone(),
            url: p.url.clone(),
            source: p.source.clone(),
            added_at: p.added_at,
            summary: p.summary.clone(),
            earlier_readings: self.db.summary_versions(p.id)?.into_iter().map(|v| Earlier { created_at: v.created_at, summary: v.summary }).collect(),
            tags: self.db.tags_with_origin(p.id)?.into_iter().map(|(tag, by_claude)| Tag { tag, by_claude }).collect(),
            collections: p.collections.clone(),
            links,
            references,
            ..Record::default()
        };
        if personal {
            r.starred = p.starred;
            r.read_state = p.read_state;
            r.notes = p.user_notes.clone();
            r.highlights = self.db.highlights_of(p.id)?.into_iter().map(|h| Mark { id: h.uid, page: h.page, quote: h.quote, comment: h.comment, created_at: h.created_at }).collect();
        }
        Ok(r)
    }

    /// Bring the papers of a `.papyrus` file into this library. A paper already here (same
    /// DOI, same PDF, or same title and year) gains what the file adds; nothing is overwritten.
    /// New papers keep Claude's reading, so they need no reading again.
    pub fn import_archive(&self, path: &Path) -> Result<ImportReport> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|_| anyhow!("{} is not a Papyrus export", path.display()))?;
        let manifest: Manifest = {
            let mut s = String::new();
            zip.by_name("manifest.json").map_err(|_| anyhow!("{} is not a Papyrus export (it has no manifest)", path.display()))?.read_to_string(&mut s)?;
            serde_json::from_str(&s).context("reading the export's manifest")?
        };
        ensure!(manifest.format == FORMAT, "{} is not a Papyrus export", path.display());
        if manifest.version > VERSION {
            bail!("This file was made by a newer Papyrus (format {}). Update Papyrus to import it.", manifest.version);
        }
        let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).filter(|n| n.starts_with("papers/") && n.ends_with(".json")).collect();

        let mut report = ImportReport::default();
        let mut records: Vec<Record> = Vec::new();
        for name in names {
            let mut s = String::new();
            match zip.by_name(&name).map_err(anyhow::Error::from).and_then(|mut f| Ok(f.read_to_string(&mut s)?)).and_then(|_| Ok(serde_json::from_str::<Record>(&s)?)) {
                Ok(r) => records.push(r),
                Err(e) => report.errors.push(format!("{name}: {e:#}")),
            }
        }
        self.backfill_hashes()?;

        // First decide where each paper goes: onto a paper already here, or in as a new one
        // under a key free in this library. Records are then put in this library's terms
        // (`[[key]]` naming the keys papers have here) before anything is compared or written.
        let mut plans: Vec<Option<(Option<i64>, String)>> = Vec::with_capacity(records.len());
        let mut reserved: HashSet<String> = HashSet::new();
        for r in &records {
            let plan = (|| {
                let pdf = r.pdf.as_deref().map(|name| read_entry(&mut zip, name)).transpose()?;
                Ok::<_, anyhow::Error>(match self.find_match(r, pdf.as_deref())? {
                    Some(id) => (Some(id), self.db.paper(id)?.key),
                    None => {
                        let key = self.fresh_key(&safe_key(&r.key), &reserved)?;
                        reserved.insert(key.clone());
                        (None, key)
                    }
                })
            })();
            match plan {
                Ok(p) => plans.push(Some(p)),
                Err(e) => {
                    report.errors.push(format!("{} ({}): {e:#}", r.title, r.key));
                    plans.push(None);
                }
            }
        }
        let renamed: HashMap<String, String> =
            records.iter().zip(&plans).filter_map(|(r, plan)| plan.as_ref().filter(|(_, key)| key != &r.key).map(|(_, key)| (r.key.clone(), key.clone()))).collect();
        if !renamed.is_empty() {
            for r in &mut records {
                r.rename_links(&renamed);
            }
        }

        // Archive key → library paper.
        let mut placed: HashMap<String, i64> = HashMap::new();
        for (r, plan) in records.iter().zip(plans) {
            let Some((existing, key)) = plan else { continue };
            let res = (|| {
                let pdf = r.pdf.as_deref().map(|name| read_entry(&mut zip, name)).transpose()?;
                let text = r.text.as_deref().map(|name| read_entry(&mut zip, name)).transpose()?;
                match existing {
                    Some(id) => self.merge_record(id, r, pdf.as_deref(), text.as_deref()).map(|queued| (id, false, queued)),
                    None => self.add_record(&key, r, pdf.as_deref(), text.as_deref()).map(|(id, queued)| (id, true, queued)),
                }
            })();
            match res {
                Ok((id, new, unread)) => {
                    placed.insert(r.key.clone(), id);
                    report.placed.push((r.key.clone(), id));
                    if new { report.added.push(id) } else { report.merged.push(id) }
                    if unread {
                        report.unread.push(id);
                    }
                }
                Err(e) => report.errors.push(format!("{} ({}): {e:#}", r.title, r.key)),
            }
        }

        // Links, once every paper has its place.
        let mut touched: HashSet<i64> = placed.values().copied().collect();
        for r in &records {
            let Some(&src) = placed.get(&r.key) else { continue };
            for l in &r.links {
                let dst = match placed.get(&l.key) {
                    Some(&id) => Some(id),
                    None => l.doi.as_deref().map(|d| self.db.find_by_doi(d)).transpose()?.flatten().map(|p| p.id),
                };
                if let Some(dst) = dst {
                    self.db.add_link(src, dst, &l.relation, &l.note)?;
                    touched.insert(dst);
                }
            }
        }
        for id in touched {
            if let Ok(p) = self.db.paper(id) {
                self.write_note(&p)?;
            }
        }
        // Papers have the keys here that comparisons name them by.
        let keys: HashMap<String, String> = placed.iter().filter_map(|(old, id)| self.db.paper(*id).ok().map(|p| (old.clone(), p.key))).filter(|(old, new)| old != new).collect();
        if let Err(e) = self.import_whole(&mut zip, &keys, &mut report) {
            report.errors.push(format!("topics and comparisons: {e:#}"));
        }
        Ok(report)
    }

    /// The collections, topics and comparisons of a whole library's export. Ones that are here
    /// already stay as they are.
    fn import_whole<R: Read + std::io::Seek>(&self, zip: &mut ZipArchive<R>, keys: &HashMap<String, String>, report: &mut ImportReport) -> Result<()> {
        let files: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
        if files.iter().any(|n| n == WHOLE) {
            let whole: Whole = serde_json::from_slice(&read_entry(zip, WHOLE)?).context("reading library.json")?;
            for name in whole.collections.iter().filter(|n| !n.trim().is_empty()) {
                self.db.create_collection(name)?;
            }
            for t in whole.topics.iter().filter(|t| !t.query.trim().is_empty()) {
                self.db.transaction(|| {
                    let id = match self.db.feed_by_query(t.query.trim())? {
                        Some(f) => f.id,
                        None => {
                            report.topics += 1;
                            self.db.put_feed(&t.query, &t.sources, t.checked_at)?
                        }
                    };
                    let have: HashSet<String> = self.db.items_of_feed(id)?.into_iter().map(|i| i.ident).collect();
                    for it in t.items.iter().filter(|i| !have.contains(&i.ident)) {
                        self.db.put_feed_item(&crate::model::FeedItem { feed_id: id, ..it.clone() })?;
                    }
                    Ok(())
                })?;
            }
        }
        for file in &files {
            // Only a plain file name: an export must not write anywhere else.
            let Some((folder, name)) = file.split_once('/').and_then(|(f, n)| Some((f, n.strip_suffix(".md")?))) else { continue };
            if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':', '\0']) {
                continue;
            }
            let doc = |zip: &mut ZipArchive<R>| -> Result<String> { Ok(String::from_utf8_lossy(&read_entry(zip, file)?).into_owned()) };
            let (path, doc, new) = match folder {
                "comparisons" => {
                    let doc = rename_compared(&doc(zip)?, keys);
                    (self.comparison_path(name, |have| have == doc)?, doc, &mut report.comparisons)
                }
                "answers" => {
                    let doc = rename_wikilinks(&doc(zip)?, keys);
                    (self.answer_path(name, |have| have == doc)?, doc, &mut report.answers)
                }
                _ => continue,
            };
            if !path.exists() {
                std::fs::write(path, doc)?;
                *new += 1;
            }
        }
        Ok(())
    }

    fn find_match(&self, r: &Record, pdf: Option<&[u8]>) -> Result<Option<i64>> {
        if let Some(d) = r.doi.as_deref().filter(|d| !d.is_empty())
            && let Some(p) = self.db.find_by_doi(d)?
        {
            return Ok(Some(p.id));
        }
        if let Some(bytes) = pdf
            && let Some(p) = self.db.find_by_hash(&content_hash(bytes))?
        {
            return Ok(Some(p.id));
        }
        let title = norm_title(&r.title);
        if title.len() < 12 {
            // Too short to tell papers apart by, unless the key says the same and no PDF differs.
            let same = |p: &Paper| p.year == r.year && norm_title(p.display_title()) == title && (p.doi.is_none() || r.doi.is_none()) && (pdf.is_none() || p.pdf.is_none());
            return Ok(self.db.find_by_key(&r.key)?.filter(same).map(|p| p.id));
        }
        Ok(self.db.papers()?.into_iter().find(|p| p.year == r.year && norm_title(p.display_title()) == title && (p.doi.is_none() || r.doi.is_none())).map(|p| p.id))
    }

    /// A paper new to this library. Returns its id and whether it waits to be read.
    fn add_record(&self, key: &str, r: &Record, pdf: Option<&[u8]>, text: Option<&[u8]>) -> Result<(i64, bool)> {
        let key = key.to_string();
        let unread = r.summary.is_none();
        let rel = pdf.map(|_| format!("pdfs/{key}.pdf"));
        if let (Some(rel), Some(bytes)) = (&rel, pdf) {
            std::fs::write(self.root.join(rel), bytes)?;
        }
        let p = Paper {
            key: key.clone(),
            doi: r.doi.clone().filter(|d| !d.is_empty()),
            title: r.title.clone(),
            authors: r.authors.clone(),
            year: r.year,
            venue: r.venue.clone(),
            abstract_: r.abstract_.clone(),
            url: r.url.clone(),
            pdf: rel.clone(),
            source: r.source.clone(),
            status: if unread { Status::Unread } else { Status::Ready },
            summary: r.summary.clone(),
            user_notes: r.notes.clone(),
            starred: r.starred,
            read_state: r.read_state,
            ..Paper::default()
        };
        let res = self.db.transaction(|| {
            let id = self.db.insert(&p)?;
            if r.added_at > 0 {
                self.db.set_added_at(id, r.added_at)?;
            }
            if let Some(bytes) = pdf {
                self.db.set_pdf_hash(id, &content_hash(bytes))?;
            }
            self.add_parts(id, r, &[], &[])?;
            if let Some(refs) = &r.references {
                self.db.set_refs(id, &refs.iter().map(|x| Reference { doi: x.doi.clone(), text: x.text.clone(), in_library: None }).collect::<Vec<_>>())?;
            }
            Ok(id)
        });
        let id = match res {
            Ok(id) => id,
            Err(e) => {
                if let Some(rel) = &rel {
                    let _ = std::fs::remove_file(self.root.join(rel));
                }
                return Err(e);
            }
        };
        if let Some(t) = text {
            std::fs::write(self.text_path(&key), t)?;
        }
        Ok((id, unread))
    }

    /// Add what a record brings to a paper already here. Returns whether it now waits to be read.
    fn merge_record(&self, id: i64, r: &Record, pdf: Option<&[u8]>, text: Option<&[u8]>) -> Result<bool> {
        let mut p = self.db.paper(id)?;
        let marks: Vec<(usize, String)> = self.db.highlights_of(id)?.into_iter().map(|h| (h.page, h.quote)).collect();
        let versions: Vec<Summary> = self.db.summary_versions(id)?.into_iter().map(|v| v.summary).collect();
        let mut unread = false;
        let mut wrote_pdf = None;
        if self.pdf_path(&p).is_none()
            && let Some(bytes) = pdf
        {
            let rel = format!("pdfs/{}.pdf", p.key);
            std::fs::write(self.root.join(&rel), bytes)?;
            p.pdf = Some(rel.clone());
            wrote_pdf = Some((rel, content_hash(bytes)));
        }
        self.db.transaction(|| {
            let mut changed = wrote_pdf.is_some();
            match (&p.summary, &r.summary) {
                (None, Some(s)) => {
                    p.summary = Some(s.clone());
                    p.status = Status::Ready;
                    p.status_detail = None;
                    changed = true;
                }
                // A different reading of the same paper is kept as an earlier one.
                (Some(mine), Some(theirs)) if mine != theirs && !versions.contains(theirs) => self.db.push_summary_version(id, theirs)?,
                _ => {}
            }
            if p.summary.is_none() && wrote_pdf.is_some() && matches!(p.status, Status::NeedsPdf | Status::Failed) {
                p.status = Status::Unread;
                p.status_detail = None;
                unread = true;
            }
            if changed {
                self.db.update(&p)?;
            }
            if let Some((_, hash)) = &wrote_pdf {
                self.db.set_pdf_hash(id, hash)?;
            }
            if r.starred && !p.starred {
                self.db.set_starred(id, true)?;
            }
            if rank(r.read_state) > rank(p.read_state) {
                self.db.set_read_state(id, r.read_state)?;
            }
            let notes = r.notes.trim();
            if !notes.is_empty() && !p.user_notes.contains(notes) {
                // Theirs may be mine, written on.
                let merged = if notes.contains(p.user_notes.trim()) { notes.to_string() } else { format!("{}\n\n---\n\n{notes}", p.user_notes.trim_end()) };
                self.db.set_user_notes(id, &merged)?;
            }
            self.add_parts(id, r, &marks, &versions)?;
            if let Some(refs) = r.references.as_ref().filter(|_| !self.db.refs_fetched(id).unwrap_or(true)) {
                self.db.set_refs(id, &refs.iter().map(|x| Reference { doi: x.doi.clone(), text: x.text.clone(), in_library: None }).collect::<Vec<_>>())?;
            }
            Ok(())
        })
        .inspect_err(|_| {
            if let Some((rel, _)) = &wrote_pdf {
                let _ = std::fs::remove_file(self.root.join(rel));
            }
        })?;
        if let Some(t) = text {
            let path = self.text_path(&p.key);
            if !path.exists() {
                std::fs::write(path, t)?;
            }
        }
        Ok(unread)
    }

    /// Tags, collections, highlights and earlier readings a record adds, skipping the
    /// highlights and readings the paper has already.
    fn add_parts(&self, id: i64, r: &Record, marks: &[(usize, String)], versions: &[Summary]) -> Result<()> {
        for t in &r.tags {
            self.db.add_tag(id, &t.tag, t.by_claude)?;
        }
        for name in r.collections.iter().filter(|n| !n.trim().is_empty()) {
            let cid = self.db.create_collection(name)?;
            self.db.set_in_collection(id, cid, true)?;
        }
        for h in &r.highlights {
            if !marks.iter().any(|(page, quote)| *page == h.page && quote.trim() == h.quote.trim()) {
                self.db.put_highlight(id, Some(&h.id), h.page, &h.quote, &h.comment, if h.created_at > 0 { h.created_at } else { now() })?;
            }
        }
        // Oldest first, so the history keeps its order.
        for e in r.earlier_readings.iter().rev() {
            if !versions.contains(&e.summary) {
                let mut s = e.summary.clone();
                if s.generated_at == 0 {
                    s.generated_at = e.created_at;
                }
                self.db.push_summary_version(id, &s)?;
            }
        }
        Ok(())
    }

    /// A key for a new paper that neither this library nor the import has taken.
    fn fresh_key(&self, base: &str, reserved: &HashSet<String>) -> Result<String> {
        let free = |k: &str| -> Result<bool> { Ok(!reserved.contains(k) && !self.db.key_taken(k)?) };
        if free(base)? {
            return Ok(base.to_string());
        }
        for c in 'b'..='z' {
            let k = format!("{base}{c}");
            if free(&k)? {
                return Ok(k);
            }
        }
        (2..).map(|n| format!("{base}-{n}")).find_map(|k| free(&k).map(|ok| ok.then_some(k)).transpose()).expect("an endless range")
    }
}

impl Record {
    /// Point `[[old]]` in the reading and notes (and the reading's related papers) at `new`.
    fn rename_links(&mut self, renamed: &HashMap<String, String>) {
        let rename = |s: &mut Summary| {
            if let Ok(mut v) = serde_json::to_value(&*s) {
                rename_in_value(&mut v, renamed);
                if let Ok(new) = serde_json::from_value(v) {
                    *s = new;
                }
            }
        };
        if let Some(s) = &mut self.summary {
            rename(s);
        }
        for e in &mut self.earlier_readings {
            rename(&mut e.summary);
        }
        self.notes = rename_wikilinks(&self.notes, renamed);
    }
}

fn read_entry<R: Read + std::io::Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut f = zip.by_name(name).map_err(|_| anyhow!("the export lists {name} but doesn't hold it"))?;
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut buf)?;
    Ok(buf)
}

fn rank(s: ReadState) -> u8 {
    match s {
        ReadState::None => 0,
        ReadState::ToRead => 1,
        ReadState::Reading => 2,
        ReadState::Read => 3,
    }
}

fn norm_title(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Rename the keys inside `[[key]]` and `[[key|label]]`, each link once (so renames that
/// chain, a → b and b → c, don't run into each other).
fn rename_wikilinks(text: &str, renamed: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i + 2]);
        rest = &rest[i + 2..];
        let end = rest.find([']', '|']).unwrap_or(rest.len());
        let key = &rest[..end];
        out.push_str(renamed.get(key).map_or(key, String::as_str));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A comparison with its papers under the keys they have here: its links, and the list at its head.
fn rename_compared(doc: &str, renamed: &HashMap<String, String>) -> String {
    let doc = rename_wikilinks(doc, renamed);
    let Some((head, rest)) = doc.split_once("\npapers: [").and_then(|(before, r)| r.split_once(']').map(|(keys, after)| ((before, keys), after))) else { return doc };
    let keys: Vec<&str> = head.1.split(", ").map(|k| renamed.get(k).map_or(k, String::as_str)).collect();
    format!("{}\npapers: [{}]{rest}", head.0, keys.join(", "))
}

fn rename_in_value(v: &mut Value, renamed: &HashMap<String, String>) {
    match v {
        Value::String(s) => *s = rename_wikilinks(s, renamed),
        Value::Array(a) => a.iter_mut().for_each(|x| rename_in_value(x, renamed)),
        Value::Object(o) => {
            // `related[].key` names a paper directly.
            if o.contains_key("relation")
                && let Some(Value::String(k)) = o.get_mut("key")
                && let Some(new) = renamed.get(k.as_str())
            {
                *k = new.clone();
            }
            o.values_mut().for_each(|x| rename_in_value(x, renamed));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::library::Config;
    use crate::model::{Finding, Link, Related};

    /// A library in a temporary folder, without touching the person's settings.
    fn lib(name: &str) -> Library {
        let root = std::env::temp_dir().join(format!("papyrus-archive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["notes", "pdfs", "text", "comparisons", "inbox", ".papyrus"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let db = Db::open(&root.join(".papyrus/library.db")).unwrap();
        Library { root, db, config: Config::default() }
    }

    fn summary(tldr: &str, related: &str) -> Summary {
        Summary {
            tldr: tldr.into(),
            key_findings: vec![Finding { finding: format!("Builds on [[{related}]]."), ..Finding::default() }],
            related: vec![Related { key: related.into(), relation: "extends".into(), note: String::new() }],
            generated_at: 100,
            ..Summary::default()
        }
    }

    fn paper(l: &Library, key: &str, doi: &str, title: &str, s: Option<Summary>) -> i64 {
        let rel = format!("pdfs/{key}.pdf");
        std::fs::write(l.root.join(&rel), format!("%PDF-1.4 {key} {doi}")).unwrap();
        std::fs::write(l.text_path(key), format!("full text of {key}")).unwrap();
        let p = Paper { key: key.into(), doi: Some(doi.into()), title: title.into(), year: Some(2014), pdf: Some(rel), status: if s.is_some() { Status::Ready } else { Status::NeedsPdf }, summary: s, ..Paper::default() };
        l.db.insert(&p).unwrap()
    }

    #[test]
    fn a_library_round_trips_and_a_second_import_only_merges() {
        let a = lib("a");
        let love = paper(&a, "love2014moderated", "10.1186/s13059-014-0550-8", "Moderated estimation of fold change", Some(summary("DESeq2.", "anders2010differential")));
        let anders = paper(&a, "anders2010differential", "10.1186/gb-2010-11-10-r106", "Differential expression analysis for sequence count data", Some(summary("DESeq.", "love2014moderated")));
        a.db.add_tag(love, "rna-seq", false).unwrap();
        a.db.set_auto_tags(love, &["shrinkage".into()]).unwrap();
        let c = a.db.create_collection("Thesis").unwrap();
        a.db.set_in_collection(love, c, true).unwrap();
        a.db.set_links_from(love, &[Link { src: love, dst: anders, relation: "extends".into(), note: "same group".into() }]).unwrap();
        a.db.set_user_notes(love, "Use for chapter 2, see [[anders2010differential]].").unwrap();
        a.db.add_highlight(love, 3, "shrunken LFCs", "key idea").unwrap();
        a.db.set_starred(love, true).unwrap();
        a.db.set_read_state(love, ReadState::Read).unwrap();
        a.db.push_summary_version(love, &summary("An older reading.", "anders2010differential")).unwrap();

        let out = a.root.join("all.papyrus");
        let rep = a.export_archive(None, &out, true).unwrap();
        assert_eq!((rep.papers, rep.pdfs), (2, 2));

        // Into a library that already holds a different paper under one of the keys.
        let b = lib("b");
        paper(&b, "anders2010differential", "10.1000/other", "Some other paper entirely", None);
        let r = b.import_archive(&out).unwrap();
        assert_eq!((r.added.len(), r.merged.len(), r.unread.len(), r.errors.len()), (2, 0, 0, 0), "{:?}", r.errors);
        let l2 = b.db.find_by_doi("10.1186/s13059-014-0550-8").unwrap().unwrap();
        let a2 = b.db.find_by_doi("10.1186/gb-2010-11-10-r106").unwrap().unwrap();
        assert_ne!(a2.key, "anders2010differential", "the taken key is not reused");
        assert_eq!(l2.status, Status::Ready);
        assert_eq!(l2.summary.as_ref().unwrap().tldr, "DESeq2.");
        assert!(l2.summary.as_ref().unwrap().key_findings[0].finding.contains(&format!("[[{}]]", a2.key)), "wikilinks follow the new key");
        assert_eq!(l2.summary.as_ref().unwrap().related[0].key, a2.key);
        assert!(l2.user_notes.contains(&format!("[[{}]]", a2.key)));
        assert!(l2.starred);
        assert_eq!(l2.read_state, ReadState::Read);
        assert_eq!(b.db.tags_with_origin(l2.id).unwrap(), vec![("rna-seq".to_string(), false), ("shrinkage".to_string(), true)]);
        assert_eq!(l2.collections, vec!["Thesis".to_string()]);
        assert_eq!(b.db.highlights_of(l2.id).unwrap().len(), 1);
        assert_eq!(b.db.summary_versions(l2.id).unwrap().len(), 1);
        assert!(b.db.links_of(l2.id).unwrap().iter().any(|x| x.other_id == a2.id && x.outgoing && x.note == "same group"));
        assert!(b.pdf_path(&l2).is_some());
        assert_eq!(std::fs::read_to_string(b.text_path(&l2.key)).unwrap(), "full text of love2014moderated");

        // Importing the same file again adds nothing twice.
        let r = b.import_archive(&out).unwrap();
        assert_eq!((r.added.len(), r.merged.len()), (0, 2));
        assert_eq!(b.db.papers().unwrap().len(), 3);
        let l3 = b.db.paper(l2.id).unwrap();
        assert_eq!(l3.user_notes, l2.user_notes);
        assert_eq!(b.db.highlights_of(l2.id).unwrap().len(), 1);
        assert_eq!(b.db.summary_versions(l2.id).unwrap().len(), 1);

        for l in [a, b] {
            let _ = std::fs::remove_dir_all(&l.root);
        }
    }

    #[test]
    fn papers_only_leaves_personal_things_out_and_merging_keeps_both_readings() {
        let a = lib("c");
        let id = paper(&a, "smith2020x", "10.1/x", "A paper about something long enough", Some(summary("Theirs.", "none")));
        a.db.set_user_notes(id, "private").unwrap();
        a.db.add_highlight(id, 0, "q", "c").unwrap();
        a.db.set_starred(id, true).unwrap();
        let out = a.root.join("shared.papyrus");
        a.export_archive(Some(&[id]), &out, false).unwrap();

        let b = lib("d");
        let mine = paper(&b, "smith2020x", "10.1/x", "A paper about something long enough", Some(summary("Mine.", "none")));
        b.db.set_user_notes(mine, "my notes").unwrap();
        let r = b.import_archive(&out).unwrap();
        assert_eq!((r.added.len(), r.merged.len()), (0, 1));
        let p = b.db.paper(mine).unwrap();
        assert_eq!(p.summary.unwrap().tldr, "Mine.", "nothing is overwritten");
        assert_eq!(b.db.summary_versions(mine).unwrap()[0].summary.tldr, "Theirs.", "their reading is kept as an earlier one");
        assert_eq!(p.user_notes, "my notes");
        assert!(!p.starred);
        assert!(b.db.highlights_of(mine).unwrap().is_empty());

        // Not an export at all.
        std::fs::write(b.root.join("bad.papyrus"), b"not a zip").unwrap();
        assert!(b.import_archive(&b.root.join("bad.papyrus")).unwrap_err().to_string().contains("not a Papyrus export"));
        for l in [a, b] {
            let _ = std::fs::remove_dir_all(&l.root);
        }
    }

    #[test]
    fn a_whole_library_moves_with_its_topics_and_comparisons() {
        use crate::model::FeedItem;
        let a = lib("whole-a");
        let one = paper(&a, "smith2020x", "10.1/x", "A paper about something long enough", Some(summary("One.", "none")));
        paper(&a, "jones2021y", "10.1/y", "Another paper about something else", Some(summary("Two.", "none")));
        a.db.create_collection("Still empty").unwrap();
        let feed = a.db.put_feed("rna splicing", &["arxiv".into()], Some(500)).unwrap();
        a.db.put_feed_item(&FeedItem { feed_id: feed, ident: "10.1/new".into(), title: "New".into(), dismissed: true, seen: true, ..FeedItem::default() }).unwrap();
        a.save_comparison(&a.db.papers().unwrap(), "", "See [[smith2020x]].").unwrap();
        a.save_answer(None, crate::Turn { question: "Who?".into(), answer: "[[smith2020x]]".into() }).unwrap();
        let out = a.root.join("all.papyrus");
        a.export_archive(None, &out, true).unwrap();

        // Where one key is taken by another paper, and a topic is followed already.
        let b = lib("whole-b");
        paper(&b, "smith2020x", "10.1/other", "Quite a different paper from that one", None);
        let r = b.import_archive(&out).unwrap();
        assert_eq!((r.topics, r.comparisons, r.errors.len()), (1, 1, 0), "{:?}", r.errors);
        assert!(r.line().contains("1 topic, 1 comparison, 1 answer"), "{}", r.line());
        assert_eq!(b.answers()[0].turns[0].answer, "[[smith2020xb]]");
        assert!(b.db.collections().unwrap().iter().any(|c| c.name == "Still empty"));
        let f = b.db.feed_by_query("rna splicing").unwrap().unwrap();
        assert_eq!((f.sources.as_slice(), f.checked_at), (&["arxiv".to_string()][..], Some(500)));
        assert!(b.db.items_of_feed(f.id).unwrap()[0].dismissed, "what was dismissed stays so");
        let docs = || std::fs::read_dir(b.root.join("comparisons")).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap()).collect::<Vec<_>>();
        let doc = docs().pop().unwrap();
        let head = doc.lines().nth(1).unwrap();
        assert!(doc.contains("See [[smith2020xb]].") && head.contains("smith2020xb") && head.contains("jones2021y"), "{doc}");
        // Again: nothing twice.
        let r = b.import_archive(&out).unwrap();
        assert_eq!((r.topics, r.comparisons, r.answers, docs().len()), (0, 0, 0, 1));

        // Only the papers, or some of them: nothing of the library's own.
        for (ids, personal) in [(None, false), (Some(&[one][..]), true)] {
            a.export_archive(ids, &out, personal).unwrap();
            let c = lib("whole-c");
            c.import_archive(&out).unwrap();
            assert!(c.db.feeds().unwrap().is_empty() && c.db.collections().unwrap().is_empty());
            let _ = std::fs::remove_dir_all(&c.root);
        }
        for l in [a, b] {
            let _ = std::fs::remove_dir_all(&l.root);
        }
    }

    #[test]
    fn wikilinks_are_renamed_once() {
        let m: HashMap<String, String> = [("smith".to_string(), "smithb".to_string()), ("smithb".to_string(), "smithbb".to_string())].into();
        assert_eq!(rename_wikilinks("see [[smith]], [[smithb|the other]] and [[jones]]", &m), "see [[smithb]], [[smithbb|the other]] and [[jones]]");
        assert_eq!(rename_wikilinks("no links [[", &m), "no links [[");
    }

    #[test]
    fn keys_from_a_file_cannot_leave_the_library() {
        assert_eq!(safe_key("../../etc/passwd"), "etcpasswd");
        assert_eq!(safe_key(""), "paper");
        assert_eq!(safe_key("love2014moderated"), "love2014moderated");
    }
}
