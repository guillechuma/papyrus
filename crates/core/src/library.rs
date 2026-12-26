//! A library on disk and the pipeline that fills it.
//!
//! ```text
//! ~/.config/papyrus/config.json   settings, including where the library is
//!                                 ($XDG_CONFIG_HOME, or PAPYRUS_CONFIG for a whole path)
//!
//! <library>/                  (default ~/Papyrus; set in Settings, or PAPYRUS_HOME)
//!   notes/<key>.md            one Markdown note per paper (Obsidian-friendly)
//!   pdfs/<key>.pdf            the PDFs
//!   .papyrus/library.db       SQLite index: papers, tags, collections, links, full-text search
//!   text/<key>.md             each paper's full text, extracted from the PDF
//!   comparisons/*.md          side-by-side comparisons of papers
//!   answers/*.md              questions asked of the library, and their answers
//! ```

use crate::agent::{Agent, Harness, LibraryContext, find_harness};
use crate::db::{Db, now};
use crate::fetch::{FullText, Input, Meta, parse_input};
use crate::model::{Link, Paper, Reference, Related, Status, Summary};
use crate::note::NoteContext;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Local reading preference, not part of a paper or its synced data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProseFont {
    #[default]
    IbmPlexSans,
    OpenMono,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub prose_font: ProseFont,
    /// Show PDF pages light on dark while the app is dark.
    pub dark_pages: bool,
    /// The library folder; empty means ~/Papyrus.
    pub library: String,
    /// What reads papers and answers questions: `claude` (Claude Code, also when empty), `pi` or `codex`.
    pub harness: String,
    /// Claude model alias or id for reading papers and answering questions.
    pub model: String,
    /// Thinking effort, for every harness: low, medium, high, xhigh or max.
    pub effort: String,
    /// Path to the `claude` executable; empty finds it on PATH.
    pub claude_path: String,
    /// pi's model, as pi names it (`provider/id`, or a pattern); empty uses pi's own default.
    pub pi_model: String,
    /// Path to the `pi` executable; empty finds it on PATH.
    pub pi_path: String,
    /// Codex's model; empty uses Codex's own default.
    pub codex_model: String,
    /// Path to the `codex` executable; empty finds it on PATH.
    pub codex_path: String,
    /// Sent to Unpaywall, which asks API users for a contact address. Empty skips Unpaywall.
    pub contact_email: String,
    /// PDFs saved here (or in its subfolders) are added automatically; empty turns it off.
    pub watch_folder: String,
    /// Let Claude look at the paper's figures as it reads (uses more of the plan).
    pub show_figures: bool,
    /// The library's proxy link, the paper's address added to its end (EZproxy's
    /// `https://login.ezproxy.example.edu/login?url=`), or with `{url}` where it goes.
    pub library_proxy: String,
    /// The home base this device syncs with (its Tailscale name, `name:port` or a URL);
    /// empty when the library stands alone.
    pub home_base: String,
    /// Which PDFs and figures a device keeps of its home base's: `all`, `some` (see
    /// [`Library::fetch_paper`]), or empty for the usual: some on a phone, all elsewhere.
    pub keep_files: String,
}

impl Config {
    /// Whether this device keeps every PDF and figure its home base has.
    pub fn keeps_all_files(&self) -> bool {
        match self.keep_files.trim() {
            "all" => true,
            "some" => false,
            _ => !cfg!(target_os = "ios"),
        }
    }

    /// A paper's DOI page through the library's proxy, when one is set.
    pub fn through_library(&self, doi: &str) -> Option<String> {
        let proxy = self.library_proxy.trim();
        if proxy.is_empty() {
            return None;
        }
        let url = format!("https://doi.org/{doi}");
        Some(if proxy.contains("{url}") { proxy.replace("{url}", &url) } else { format!("{proxy}{url}") })
    }

    /// The harness that reads papers.
    pub fn harness(&self) -> Harness {
        Harness::parse(&self.harness)
    }

    /// The model the harness reads with: Claude's (opus when unset), or another's (empty for its default).
    pub fn reading_model(&self) -> String {
        self.model_of(self.harness())
    }

    /// The model `harness` reads with when it is the one that reads.
    pub fn model_of(&self, harness: Harness) -> String {
        match harness {
            Harness::Claude => or(&self.model, "opus"),
            Harness::Pi => self.pi_model.trim().to_string(),
            Harness::Codex => self.codex_model.trim().to_string(),
        }
    }

    pub fn set_model_of(&mut self, harness: Harness, model: String) {
        match harness {
            Harness::Claude => self.model = model,
            Harness::Pi => self.pi_model = model,
            Harness::Codex => self.codex_model = model,
        }
    }

    /// Where `harness`'s program is: the path in the settings, there or not, or where it is found.
    pub fn program_of(&self, harness: Harness) -> Option<PathBuf> {
        let configured = match harness {
            Harness::Claude => &self.claude_path,
            Harness::Pi => &self.pi_path,
            Harness::Codex => &self.codex_path,
        };
        find_harness(harness, Some(configured))
    }

    /// Whether `harness` is installed here. Being signed in is another matter.
    pub fn has_program(&self, harness: Harness) -> bool {
        self.program_of(harness).is_some_and(|p| p.is_file())
    }

    /// The reader as people see it: "Claude (opus, medium effort)".
    pub fn describe_reader(&self) -> String {
        crate::agent::describe(self.harness(), &self.reading_model(), &self.reading_effort())
    }

    /// The thinking effort (medium when unset).
    pub fn reading_effort(&self) -> String {
        or(&self.effort, "medium")
    }
}

fn or(v: &str, default: &str) -> String {
    if v.trim().is_empty() { default.to_string() } else { v.trim().to_string() }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            library: String::new(),
            harness: Harness::Claude.as_str().into(),
            model: "opus".into(),
            effort: "medium".into(),
            claude_path: String::new(),
            pi_model: String::new(),
            pi_path: String::new(),
            codex_model: String::new(),
            codex_path: String::new(),
            contact_email: String::new(),
            watch_folder: String::new(),
            show_figures: false,
            library_proxy: String::new(),
            home_base: String::new(),
            keep_files: String::new(),
            prose_font: ProseFont::default(),
            dark_pages: false,
        }
    }
}

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// `~/x` → `$HOME/x`.
pub fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if p == "~" => home(),
        None => PathBuf::from(p),
    }
}

/// Where settings live: `$PAPYRUS_CONFIG`, else `$XDG_CONFIG_HOME/papyrus/config.json`, else
/// `~/.config/papyrus/config.json`. On iOS, in the app's own Application Support.
pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("PAPYRUS_CONFIG") {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "ios") {
        return home().join("Library/Application Support/papyrus/config.json");
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"));
    base.join("papyrus").join("config.json")
}

impl Config {
    /// The settings on disk, or the defaults where there are none yet. Ones that can't be read (a
    /// slip while editing them by hand) are an error, never the defaults: those name another
    /// library, and saving them would lose what was set.
    pub fn read() -> Result<Config> {
        Config::read_from(&config_path())
    }

    fn read_from(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).map_err(|e| anyhow!("The settings in {} can't be read: {e}. Correct the file, then open Papyrus again", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// [`Config::read`] for what runs already and can't stop: while the settings can't be read, the
    /// last ones that could.
    pub fn load() -> Config {
        static LAST: std::sync::Mutex<Option<(PathBuf, Config)>> = std::sync::Mutex::new(None);
        let path = config_path();
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        match Config::read_from(&path) {
            Ok(c) => {
                *last = Some((path, c.clone()));
                c
            }
            Err(_) => last.as_ref().filter(|(p, _)| *p == path).map(|(_, c)| c.clone()).unwrap_or_default(),
        }
    }

    /// Change the settings on disk. Ones that can't be read are left as they are, not replaced.
    pub fn change(with: impl FnOnce(&mut Config)) -> Result<Config> {
        let mut c = Config::read()?;
        with(&mut c);
        c.save()?;
        Ok(c)
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // A name of its own: on the first run several threads save the settings at once.
        static SAVES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.tmp{}-{n}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, &path)?;
        Ok(())
    }
}

/// How often followed topics are looked at, and how long one that failed waits, in seconds.
const FEEDS_EVERY: i64 = 6 * 3600;
const FEEDS_RETRY: i64 = 30 * 60;

/// Where the time a topic was last tried is kept. Not with the topic: that would send it to every
/// device each time.
pub(crate) fn feed_tried(id: i64) -> String {
    format!("feed_tried:{id}")
}

pub struct Library {
    pub root: PathBuf,
    pub db: Db,
    pub config: Config,
}

/// The library folder: `$PAPYRUS_HOME`, else the one in the config, else `~/Papyrus`. An iOS
/// app has one place for it, its Documents (whose path changes when the app is updated, so it
/// is never kept in the config).
pub fn default_root() -> PathBuf {
    if let Some(p) = std::env::var_os("PAPYRUS_HOME") {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "ios") {
        return home().join("Documents/Papyrus");
    }
    let c = Config::load();
    if !c.library.trim().is_empty() {
        return expand(c.library.trim());
    }
    home().join("Papyrus")
}

const STOP: &[&str] = &["a", "an", "the", "of", "on", "in", "for", "and", "to", "with", "from", "by", "at", "is", "are", "via", "toward", "towards", "using", "how", "why", "what", "do", "does"];

fn ascii_word(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => Some('a'),
            'é' | 'è' | 'ë' | 'ê' => Some('e'),
            'í' | 'ì' | 'ï' | 'î' => Some('i'),
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => Some('o'),
            'ú' | 'ù' | 'ü' | 'û' => Some('u'),
            'ñ' => Some('n'),
            'ç' => Some('c'),
            c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

/// `smith2023crispr`: first author's family name, year, first meaningful title word.
pub fn citekey(authors: &[String], year: Option<i32>, title: &str) -> String {
    let family = authors.first().map(|a| ascii_word(a.rsplit(' ').next().unwrap_or(a).to_lowercase().as_str())).unwrap_or_default();
    let word = title.split_whitespace().map(|w| ascii_word(&w.to_lowercase())).find(|w| w.len() > 2 && !STOP.contains(&w.as_str())).unwrap_or_default();
    let mut key = format!("{}{}{}", if family.is_empty() { "anon" } else { &family }, year.map(|y| y.to_string()).unwrap_or_default(), word);
    key.truncate(40);
    key
}

/// When a file was last changed, in seconds since 1970.
pub(crate) fn modified(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// What the key of a paper starts with until its authors, year and title are known. No citation
/// key has a hyphen there.
const PROVISIONAL: &str = "new-";

/// Whether a key is one a paper was added under, to be replaced. They used to be `new` and the
/// time, in digits.
fn is_provisional(key: &str) -> bool {
    key.starts_with(PROVISIONAL)
        || key.strip_prefix("new").is_some_and(|rest| {
            let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            after.len() < rest.len() && (after.len() <= 1 || after.starts_with('-'))
        })
}

/// A fingerprint of a file's bytes, to spot the same PDF added twice (not cryptographic).
pub fn content_hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:x}-{h:016x}", bytes.len())
}

/// A permanent refusal, not an I/O failure to retry on the next sync.
#[derive(Debug)]
pub struct PdfConflict;

impl std::fmt::Display for PdfConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This paper already has a different PDF. The original was not replaced.")
    }
}

impl std::error::Error for PdfConflict {}

/// A comparison saved in `comparisons/`.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub path: PathBuf,
    /// The papers' keys, in the order they were compared.
    pub papers: Vec<String>,
    pub focus: String,
    pub generated: i64,
    /// What it says, without its front matter and heading.
    pub text: String,
}

impl Comparison {
    /// What [`Library::save_comparison`] wrote, or nothing for another file.
    fn parse(doc: &str, path: PathBuf) -> Option<Comparison> {
        let (head, text) = doc.strip_prefix("---\n")?.split_once("\n---\n")?;
        let field = |name: &str| head.lines().find_map(|l| l.strip_prefix(name)).map(str::trim);
        let papers = field("papers:")?.strip_prefix('[')?.strip_suffix(']')?.split(',').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
        let text = text.trim();
        let text = if text.starts_with("# [[") { text.split_once('\n').map_or("", |(_, rest)| rest.trim()) } else { text };
        Some(Comparison {
            papers,
            focus: field("focus:").unwrap_or_default().trim_matches('"').to_string(),
            generated: field("generated:").and_then(|g| g.parse().ok()).unwrap_or(0),
            text: text.to_string(),
            path,
        })
    }
}

/// A focus as it is saved: on one line, without the quotes that go around it.
fn one_line(focus: &str) -> String {
    focus.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'")
}

/// `name.md` in `dir`, or `name-2.md` and so on where that is another one, which `same` tells from
/// what a file says.
pub(crate) fn free_path(dir: &Path, name: &str, same: impl Fn(&str) -> bool) -> Result<PathBuf> {
    for n in 1.. {
        let path = dir.join(if n == 1 { format!("{name}.md") } else { format!("{name}-{n}.md") });
        match std::fs::read(&path) {
            Ok(doc) if !same(&String::from_utf8_lossy(&doc)) => continue,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("reading {}", path.display())),
            _ => return Ok(path),
        }
    }
    unreachable!("an endless range")
}

impl Library {
    pub fn open(root: impl Into<PathBuf>) -> Result<Library> {
        let root = root.into();
        // First: without its settings, this may not be the library that was meant.
        let settings = Config::read()?;
        for d in ["notes", "pdfs", "text", "comparisons", "inbox", ".papyrus"] {
            std::fs::create_dir_all(root.join(d)).with_context(|| format!("creating {}", root.join(d).display()))?;
        }
        // Libraries made before the full text was visible kept it in .papyrus/text.
        let old = root.join(".papyrus/text");
        if let Ok(entries) = std::fs::read_dir(&old) {
            for e in entries.flatten() {
                let to = root.join("text").join(e.file_name());
                if !to.exists() {
                    let _ = std::fs::rename(e.path(), to);
                }
            }
            let _ = std::fs::remove_dir(&old);
        }
        let db = Db::open(&root.join(".papyrus/library.db"))?;
        // Settings used to live inside the library; carry them over once.
        let old = root.join(".papyrus/config.json");
        let config = if !config_path().exists() && old.exists() {
            std::fs::read_to_string(&old).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
        } else {
            settings
        };
        let lib = Library { root, db, config };
        if !config_path().exists() {
            lib.save_config()?;
            let _ = std::fs::remove_file(old);
        }
        Ok(lib)
    }

    pub fn save_config(&self) -> Result<()> {
        self.config.save()
    }

    pub fn note_path(&self, key: &str) -> PathBuf {
        self.root.join("notes").join(format!("{key}.md"))
    }

    pub fn text_path(&self, key: &str) -> PathBuf {
        self.root.join("text").join(format!("{key}.md"))
    }

    /// Where a paper's figures are kept.
    pub fn figures_dir(&self, key: &str) -> PathBuf {
        self.root.join("figures").join(key)
    }

    /// A paper's figures, found in its PDF the first time they're asked for.
    pub fn figures(&self, p: &Paper) -> Result<Vec<crate::figures::Figure>> {
        let dir = self.figures_dir(&p.key);
        if let Some(f) = crate::figures::load(&dir) {
            return Ok(f);
        }
        match self.pdf_path(p) {
            Some(pdf) => crate::figures::extract(&pdf, &dir),
            None => Ok(Vec::new()),
        }
    }

    /// Find the figures of papers that came with their PDF and without being read here (from a
    /// device's own library, say), and add them to their notes. Returns how many papers.
    pub fn cut_missing_figures(&self) -> Result<usize> {
        let mut n = 0;
        for p in self.db.papers()? {
            let dir = self.figures_dir(&p.key);
            // One being read gets its figures then.
            if p.status.busy() || self.pdf_path(&p).is_none() || crate::figures::load(&dir).is_some() {
                continue;
            }
            if let Err(e) = self.figures(&p) {
                eprintln!("figures of {}: {e:#}", p.key);
                continue;
            }
            match self.db.find_by_key(&p.key)? {
                Some(p) => {
                    self.write_note(&p)?;
                    self.db.touch(p.id)?;
                    n += 1;
                }
                // Removed or renamed meanwhile.
                None => drop(std::fs::remove_dir_all(dir)),
            }
        }
        Ok(n)
    }

    pub fn pdf_path(&self, p: &Paper) -> Option<PathBuf> {
        p.pdf.as_ref().map(|rel| self.root.join(rel)).filter(|p| p.is_file())
    }

    pub fn agent(&self) -> Result<Agent> {
        let harness = self.config.harness();
        let exe = self
            .config
            .program_of(harness)
            .ok_or_else(|| anyhow!("Couldn't find the `{}` command. Install {} or set its path in Settings.", harness.exe(), harness.program()))?;
        Ok(Agent { harness, exe, model: self.config.reading_model(), effort: self.config.reading_effort() })
    }

    pub(crate) fn unique_key(&self, base: &str, current: Option<&str>) -> Result<String> {
        let base = if base.is_empty() { "paper" } else { base };
        if Some(base) == current || !self.db.key_taken(base)? {
            return Ok(base.to_string());
        }
        for c in 'b'..='z' {
            let k = format!("{base}{c}");
            if Some(k.as_str()) == current || !self.db.key_taken(&k)? {
                return Ok(k);
            }
        }
        // More than an alphabet of them.
        let mut n = 27;
        loop {
            let k = format!("{base}-{n}");
            if Some(k.as_str()) == current || !self.db.key_taken(&k)? {
                return Ok(k);
            }
            n += 1;
        }
    }

    /// Save an edit of a paper's notes, made to them as they were in `base`. What was changed
    /// elsewhere since is kept (see [`crate::merge`]); with no `base`, `notes` replaces it all.
    /// Returns whether both versions of some lines had to be kept.
    pub fn edit_notes(&self, id: i64, base: Option<&str>, notes: &str) -> Result<bool> {
        let kept_both = self.db.transaction(|| {
            let merged = match base {
                Some(base) => crate::merge::merge(base, &self.db.paper(id)?.user_notes, notes),
                None => crate::merge::Merged { text: notes.to_string(), kept_both: false },
            };
            self.db.set_user_notes(id, &merged.text)?;
            Ok(merged.kept_both)
        })?;
        self.write_note(&self.db.paper(id)?)?;
        Ok(kept_both)
    }

    /// Add a paper from what the person typed (DOI, arXiv id, link or PDF path). Returns its id
    /// and whether it was already in the library. The record starts `queued`; call
    /// [`Library::process`] to fetch, read and summarize it.
    pub fn add(&self, raw: &str) -> Result<(i64, bool)> {
        let input = parse_input(raw)?;
        let doi = match &input {
            Input::Doi(d) => Some(d.clone()),
            Input::Arxiv(a) => Some(format!("10.48550/arXiv.{a}")),
            _ => None,
        };
        if let Some(d) = &doi {
            if let Some(p) = self.db.find_by_doi(d)? {
                return Ok((p.id, true));
            }
        }
        let mut hash = None;
        if let Input::PdfFile(path) = &input {
            self.backfill_hashes()?;
            let h = content_hash(&std::fs::read(path).with_context(|| format!("reading {}", path.display()))?);
            if let Some(p) = self.db.find_by_hash(&h)? {
                return Ok((p.id, true));
            }
            // The PDF of a paper already here (fetched through a library's access, say): it goes
            // to that paper, and is read if the paper was waiting for it.
            if let Some(other) = crate::extract::pdf_dois(path).iter().find_map(|d| self.db.find_by_doi(d).ok().flatten()) {
                if other.pdf.is_some() {
                    return Ok((other.id, true));
                }
                let was = other.status;
                self.attach_pdf(other.id, path)?;
                if was == Status::Unread {
                    self.db.set_status(other.id, Status::Unread, None)?;
                    return Ok((other.id, true));
                }
                return Ok((other.id, false));
            }
            hash = Some(h);
        }
        // Random, so that papers added at the same moment (by two devices, say) don't share a key,
        // and with it a PDF.
        let provisional = format!("{PROVISIONAL}{}", self.db.new_uid()?);
        let mut p = Paper { key: provisional, doi, status: Status::Queued, ..Paper::default() };
        match &input {
            Input::PdfFile(path) => {
                p.title = path.file_stem().map(|s| s.to_string_lossy().replace(['_', '-'], " ")).unwrap_or_default();
                p.source = Some("local".into());
                let rel = format!("pdfs/{}.pdf", p.key);
                std::fs::copy(path, self.root.join(&rel)).with_context(|| format!("copying {}", path.display()))?;
                p.pdf = Some(rel);
            }
            Input::PdfUrl(u) => {
                p.url = Some(u.clone());
                p.source = Some("url".into());
            }
            Input::Arxiv(a) => p.url = Some(format!("https://arxiv.org/abs/{a}")),
            Input::Doi(d) => p.url = Some(format!("https://doi.org/{d}")),
        }
        let id = self.db.insert(&p)?;
        if let Some(h) = hash {
            self.db.set_pdf_hash(id, &h)?;
        }
        Ok((id, false))
    }

    /// Fingerprint PDFs stored before fingerprints existed, so a copy added later is spotted.
    pub fn backfill_hashes(&self) -> Result<()> {
        for (id, rel) in self.db.papers_without_hash()? {
            if let Ok(bytes) = std::fs::read(self.root.join(rel)) {
                self.db.set_pdf_hash(id, &content_hash(&bytes))?;
            }
        }
        Ok(())
    }

    /// Whether a paper's PDF here is the very file at `path`.
    pub fn holds(&self, id: i64, path: &Path) -> Result<bool> {
        let Some(pdf) = self.pdf_path(&self.db.paper(id)?) else { return Ok(false) };
        let read = |p: &Path| std::fs::read(p).with_context(|| format!("reading {}", p.display()));
        Ok(read(&pdf)? == read(path)?)
    }

    /// Why a PDF that [`Library::add`] took for a paper already here was not kept, if the library
    /// doesn't have it: a supplement gives its paper's DOI, and so does another version of it.
    pub fn not_kept(&self, id: i64, path: &Path) -> Result<Option<String>> {
        if self.holds(id, path)? {
            return Ok(None);
        }
        let p = self.db.paper(id)?;
        Ok(Some(format!("It gives the DOI of “{}”, which is in the library with another PDF, so it was not added", p.display_title())))
    }

    /// Fill a missing PDF. A stale selection or upload must never replace an original.
    pub fn attach_pdf(&self, id: i64, path: &Path) -> Result<()> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        if !bytes.starts_with(b"%PDF-") {
            bail!("{} is not a PDF", path.display());
        }
        let hash = content_hash(&bytes);
        let staged = self.stage(&self.root.join("pdfs"), &bytes)?;
        self.db.transaction(|| {
            let mut p = self.db.paper(id)?;
            let rel = p.pdf.get_or_insert_with(|| format!("pdfs/{}.pdf", p.key));
            let dst = self.root.join(rel);
            staged.publish_pdf(&dst, &bytes)?;
            self.db.set_pdf_hash(id, &hash)?;
            p.source = Some("local".into());
            p.status = Status::Queued;
            p.status_detail = None;
            self.db.update(&p)
        })
    }

    /// One line per paper for the agent: `key | year | title | tags | tldr`. Those closest to
    /// what `about` says come first, then the newest: the agent is given only so many.
    pub fn catalog(&self, about: &str, except: Option<i64>) -> Result<Vec<String>> {
        let rank: std::collections::HashMap<i64, usize> = self.db.relevant(about)?.into_iter().enumerate().map(|(i, id)| (id, i)).collect();
        let mut papers = self.db.papers()?;
        papers.sort_by_key(|p| rank.get(&p.id).copied().unwrap_or(usize::MAX));
        Ok(papers
            .iter()
            .filter(|p| Some(p.id) != except && p.status == Status::Ready)
            .map(|p| {
                let tldr = p.summary.as_ref().map(|s| s.tldr.as_str()).unwrap_or("");
                format!("{} | {} | {} | {} | {}", p.key, p.year.map(|y| y.to_string()).unwrap_or_default(), p.display_title(), p.tags.join(", "), tldr)
            })
            .collect())
    }

    fn apply_meta(p: &mut Paper, m: Meta) {
        if !m.title.is_empty() {
            p.title = m.title;
        }
        if !m.authors.is_empty() {
            p.authors = m.authors;
        }
        p.year = m.year.or(p.year);
        p.venue = m.venue.or(p.venue.take());
        p.abstract_ = m.abstract_.or(p.abstract_.take());
        // An arXiv paper keeps its arXiv DOI: it is what finds the PDF and what dedupes a re-add.
        let arxiv = p.doi.as_deref().is_some_and(|d| d.to_ascii_lowercase().starts_with("10.48550/arxiv."));
        if !arxiv {
            p.doi = m.doi.or(p.doi.take());
        }
        if p.url.is_none() {
            p.url = m.url;
        }
    }

    /// Give a paper its real citation key once its authors, year and title are known, moving
    /// its files along.
    pub(crate) fn rekey(&self, p: &mut Paper) -> Result<()> {
        if !is_provisional(&p.key) || p.title.is_empty() {
            return Ok(());
        }
        let key = self.unique_key(&citekey(&p.authors, p.year, &p.title), Some(&p.key))?;
        self.change_key(p, key)
    }

    /// Give a paper another key, moving its files along. The key must be free. If the record can't
    /// be written, the files stay where it says they are.
    pub(crate) fn change_key(&self, p: &mut Paper, key: String) -> Result<()> {
        if key == p.key {
            return Ok(());
        }
        self.preserve_note(&p.key)?;
        let mut new = Paper { key, ..p.clone() };
        let pdf = self.pdf_path(p).map(|from| (from, format!("pdfs/{}.pdf", new.key)));
        if let Some((_, rel)) = &pdf {
            new.pdf = Some(rel.clone());
        }
        self.db.update(&new)?;
        if let Some((from, rel)) = pdf
            && std::fs::rename(from, self.root.join(rel)).is_err()
        {
            new.pdf = p.pdf.clone();
            self.db.update(&new)?;
        }
        let _ = std::fs::rename(self.text_path(&p.key), self.text_path(&new.key));
        let _ = std::fs::rename(self.figures_dir(&p.key), self.figures_dir(&new.key));
        let _ = std::fs::remove_file(self.note_path(&p.key));
        *p = new;
        Ok(())
    }

    fn step(&self, p: &mut Paper, status: Status, detail: &str, progress: &mut dyn FnMut(Status, &str)) -> Result<()> {
        p.status = status;
        p.status_detail = Some(detail.to_string());
        self.db.set_status(p.id, status, Some(detail))?;
        progress(status, detail);
        Ok(())
    }

    /// Fetch, read and summarize a queued paper. Errors are recorded on the paper too.
    pub fn process(&self, id: i64, progress: &mut dyn FnMut(Status, &str)) -> Result<()> {
        let r = self.process_inner(id, progress);
        // A paper removed meanwhile has nothing to record it on.
        if let Err(e) = &r
            && self.db.paper(id).is_ok()
        {
            let msg = format!("{e:#}");
            if e.is::<crate::agent::LimitReached>() {
                // It waits to be read later; nothing is wrong with it.
                self.db.set_status(id, Status::Queued, Some(&msg))?;
                progress(Status::Queued, &msg);
                return r;
            }
            self.db.set_status(id, Status::Failed, Some(&msg))?;
            progress(Status::Failed, &msg);
            if let Ok(p) = self.db.paper(id) {
                self.write_note(&p).ok();
            }
        }
        r
    }

    fn process_inner(&self, id: i64, progress: &mut dyn FnMut(Status, &str)) -> Result<()> {
        let mut p = self.db.paper(id)?;
        let fetcher = crate::fetch::Fetcher::new(Some(self.config.contact_email.clone()));
        let mut text: Option<String> = None;

        // 1. Metadata and full text.
        self.step(&mut p, Status::Fetching, "Looking up the paper…", progress)?;
        // A link that could not be looked up when it was added.
        if p.doi.is_none() && p.pdf.is_none() {
            p.doi = p.url.as_deref().and_then(|u| fetcher.link_doi(u));
        }
        if let Some(doi) = p.doi.clone() {
            match fetcher.meta(&doi) {
                Ok(mut m) => {
                    let refs = m.references.take();
                    Self::apply_meta(&mut p, m);
                    if let Some(refs) = refs {
                        self.db.set_refs(p.id, &refs)?;
                    }
                    if let Some(d) = &p.doi {
                        if let Some(other) = self.db.find_by_doi(d)?.filter(|o| o.id != p.id) {
                            bail!("Already in the library as {} ({d})", other.key);
                        }
                    }
                }
                Err(e) if p.pdf.is_none() => bail!("Couldn't find {doi}: {e:#}"),
                Err(_) => {}
            }
            self.db.update(&p)?;
            self.rekey(&mut p)?;
        }
        if p.pdf.is_none() {
            let found = if let Some(doi) = p.doi.clone() {
                let mut log = |m: &str| {
                    let _ = self.db.set_status(id, Status::Fetching, Some(m));
                    progress(Status::Fetching, m);
                };
                fetcher.full_text(&doi, &mut log)
            } else if let Some(url) = p.url.clone() {
                fetcher.get_pdf(&url).map(|bytes| FullText::Pdf { bytes, source: "url".into(), url }).map_err(|e| vec![format!("{e:#}")])
            } else {
                Err(vec!["nothing to fetch".into()])
            };
            match found {
                Ok(FullText::Pdf { bytes, source, url }) => {
                    let rel = format!("pdfs/{}.pdf", p.key);
                    let dst = self.root.join(&rel);
                    self.stage(&self.root.join("pdfs"), &bytes)?.publish_pdf(&dst, &bytes)?;
                    self.db.set_pdf_hash(p.id, &content_hash(&bytes))?;
                    p.pdf = Some(rel);
                    p.source = Some(source);
                    if p.url.is_none() {
                        p.url = Some(url);
                    }
                }
                Ok(FullText::Text { markdown, source, .. }) => {
                    p.source = Some(source);
                    text = Some(markdown);
                }
                Err(tried) => {
                    p.status = Status::NeedsPdf;
                    p.status_detail = Some(format!("No open-access full text found. Choose the PDF to finish.\n{}", tried.join("\n")));
                    self.db.update(&p)?;
                    let p = self.db.paper(id)?;
                    self.write_note(&p)?;
                    progress(Status::NeedsPdf, "No open-access full text found");
                    return Ok(());
                }
            }
            self.db.update(&p)?;
        }

        // 2. Text.
        if text.is_none() {
            let pdf = self.pdf_path(&p).ok_or_else(|| anyhow!("The PDF is missing"))?;
            self.step(&mut p, Status::Extracting, "Reading the PDF…", progress)?;
            let ex = crate::extract::pdf_to_markdown(&pdf)?;
            if !crate::extract::has_text(&ex.markdown) {
                bail!("This PDF has no text layer (a scan?), so it can't be read yet");
            }
            if p.doi.is_none() {
                if let Some(doi) = ex.doi.clone() {
                    if let Some(other) = self.db.find_by_doi(&doi)?.filter(|o| o.id != p.id) {
                        bail!("Already in the library as {} ({})", other.key, other.display_title());
                    }
                    p.doi = Some(doi.clone());
                    if let Ok(m) = fetcher.meta(&doi) {
                        Self::apply_meta(&mut p, m);
                    }
                }
            }
            if p.title.is_empty() || p.source.as_deref() == Some("local") && p.authors.is_empty() {
                if let Some(t) = ex.title.clone() {
                    p.title = t;
                }
            }
            text = Some(ex.markdown);
            self.db.update(&p)?;
        }
        let text = text.unwrap_or_default();
        std::fs::write(self.text_path(&p.key), &text)?;

        let agent = self.agent()?;
        self.read_text(&mut p, &text, &agent, progress)
    }

    /// Have Claude read a paper's text, then file the reading (steps 3 and 4 of `process`).
    fn read_text(&self, p: &mut Paper, text: &str, agent: &Agent, progress: &mut dyn FnMut(Status, &str)) -> Result<()> {
        // Its figures, for the app and the note (a PDF that defeats it still gets read), and for
        // Claude to look at when that's on.
        let figures = self.figures(p).unwrap_or_default();
        let shown: Vec<String> = if self.config.show_figures {
            figures
                .iter()
                .map(|f| {
                    let cap: String = f.caption.chars().take(160).collect();
                    format!("{} (p. {}) — {cap}", f.file, f.page)
                })
                .collect()
        } else {
            Vec::new()
        };
        self.step(p, Status::Summarizing, &format!("{} is reading the paper…", agent.describe()), progress)?;
        // What the paper is about: its title and abstract, or how its text begins.
        let about = format!("{} {}", p.title, p.abstract_.clone().unwrap_or_else(|| text.chars().take(3000).collect()));
        let ctx = LibraryContext { tags: self.db.tag_counts()?.into_iter().map(|t| (t.tag, t.count)).collect(), catalog: self.catalog(&about, Some(p.id))? };
        let mut hints = String::new();
        if !p.title.is_empty() && p.source.as_deref() != Some("local") || p.doi.is_some() {
            hints = format!(
                "title: {}\nauthors: {}\nyear: {}\nvenue: {}\ndoi: {}",
                p.title,
                p.authors.join("; "),
                p.year.map(|y| y.to_string()).unwrap_or_default(),
                p.venue.clone().unwrap_or_default(),
                p.doi.clone().unwrap_or_default()
            );
        }
        // Looking at figures, it runs in their folder: a paper's text can't have it open the others.
        let folder = if shown.is_empty() { self.root.clone() } else { self.figures_dir(&p.key) };
        let mut summary = agent.summarize(text, &hints, &ctx, &shown, &folder)?;
        // Page references must name pages the PDF has.
        crate::pages::check_summary(&mut summary, crate::pages::count(text));
        crate::pages::check_excerpts(&mut summary, text);
        // So must code and accession numbers be the paper's.
        crate::sources::check_summary(&mut summary, text);

        // Fill gaps from the agent's reading.
        if p.title.is_empty() || p.source.as_deref() == Some("local") && p.authors.is_empty() {
            p.title = summary.title.clone();
        }
        if p.authors.is_empty() {
            p.authors = summary.authors.clone();
        }
        p.year = p.year.or(summary.year);
        if p.venue.is_none() && !summary.venue.is_empty() {
            p.venue = Some(summary.venue.clone());
        }
        if p.doi.is_none()
            && let Some(doi) = crate::fetch::find_doi(&summary.doi)
        {
            match self.db.find_by_doi(&doi)? {
                // Read already, so it stays, linked to the one that has the DOI: they may be a
                // preprint and its article, and which to keep is for the person to say.
                Some(other) => {
                    if !summary.related.iter().any(|r| r.key == other.key) {
                        summary.related.push(Related { key: other.key, relation: "same-work".into(), note: format!("Both give the DOI {doi}.") });
                    }
                }
                None => p.doi = Some(doi),
            }
        }
        self.rekey(p)?;
        let new_text = self.text_path(&p.key);
        if !new_text.exists() {
            std::fs::write(new_text, text)?;
        }
        let affected = self.db.transaction(|| self.store_summary(p, summary))?;
        self.refresh_reading_notes(p.id, affected)?;
        progress(Status::Ready, "Done");
        Ok(())
    }

    /// Called inside the reading transaction. Return the neighbors whose notes changed.
    fn store_summary(&self, p: &mut Paper, summary: Summary) -> Result<Vec<i64>> {
        let mut links = Vec::new();
        for r in &summary.related {
            if let Some(other) = self.db.find_by_key(r.key.trim().trim_matches(['[', ']']))? {
                if other.id != p.id {
                    links.push(Link { src: p.id, dst: other.id, relation: r.relation.clone(), note: r.note.clone() });
                }
            }
        }
        let before: Vec<i64> = self.db.links_of(p.id)?.into_iter().map(|l| l.other_id).collect();
        if let Some(old) = p.summary.take() {
            self.db.push_summary_version(p.id, &old)?;
        }
        self.db.set_auto_tags(p.id, &summary.tags)?;
        self.db.set_links_from(p.id, &links)?;
        p.summary = Some(summary);
        p.status = Status::Ready;
        p.status_detail = None;
        self.db.update(p)?;
        Ok(links.iter().map(|l| l.dst).chain(before).collect())
    }

    /// Write generated files only after the history, tags, links and index have committed.
    fn refresh_reading_notes(&self, id: i64, mut others: Vec<i64>) -> Result<()> {
        self.write_note(&self.db.paper(id)?)?;
        others.extend(self.db.refs_of(id)?.into_iter().filter_map(|r| r.in_library));
        others.extend(self.db.cited_by(id)?);
        others.sort_unstable();
        others.dedup();
        for o in others.into_iter().filter(|o| *o != id) {
            if let Ok(other) = self.db.paper(o) {
                self.write_note(&other).ok();
            }
        }
        Ok(())
    }

    /// Read a paper again from its saved full text, optionally with another model or effort.
    /// The current reading is kept in the paper's history.
    pub fn reread(&self, id: i64, model: Option<&str>, effort: Option<&str>, progress: &mut dyn FnMut(Status, &str)) -> Result<()> {
        let mut p = self.db.paper(id)?;
        let text = std::fs::read_to_string(self.text_path(&p.key)).ok().filter(|t| !t.trim().is_empty());
        let Some(text) = text else {
            // Nothing saved: start from the beginning.
            return self.process(id, progress);
        };
        let mut agent = self.agent()?;
        if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
            agent.model = m.trim().to_string();
        }
        if let Some(e) = effort.filter(|e| !e.trim().is_empty()) {
            agent.effort = e.trim().to_string();
        }
        let had = p.summary.is_some();
        let r = self.read_text(&mut p, &text, &agent, progress);
        if let Err(e) = &r {
            let msg = format!("{e:#}");
            if e.is::<crate::agent::LimitReached>() {
                self.db.set_status(id, Status::Queued, Some(&msg))?;
                progress(Status::Queued, &msg);
                return r;
            }
            // A failed re-read leaves the earlier reading in place.
            if had {
                self.db.set_status(id, Status::Ready, None)?;
            } else {
                self.db.set_status(id, Status::Failed, Some(&msg))?;
            }
            progress(Status::Failed, &msg);
        }
        r
    }

    /// Bring back an earlier reading; the current one goes into the history.
    pub fn restore_summary(&self, version: i64, paper: i64) -> Result<()> {
        let affected = self.db.transaction(|| {
            let mut p = self.db.paper(paper)?;
            if p.status.busy() {
                bail!("Wait for the current reading to finish before restoring an earlier one");
            }
            let v = self.db.summary_versions(paper)?.into_iter().find(|v| v.id == version).context("That earlier reading is gone")?;
            self.db.delete_summary_version(version)?;
            self.store_summary(&mut p, v.summary)
        })?;
        self.refresh_reading_notes(paper, affected)
    }

    /// Fetch (or fetch again) a paper's reference list from Crossref.
    pub fn fetch_refs(&self, id: i64) -> Result<Vec<Reference>> {
        let p = self.db.paper(id)?;
        let doi = p.doi.clone().filter(|d| !d.to_ascii_lowercase().starts_with("10.48550/arxiv."));
        let refs = match doi {
            Some(d) => crate::fetch::Fetcher::new(Some(self.config.contact_email.clone())).crossref(&d)?.references.unwrap_or_default(),
            // arXiv and local papers have no Crossref record.
            None => Vec::new(),
        };
        self.db.set_refs(id, &refs)?;
        let refs = self.db.refs_of(id)?;
        let mut touched: Vec<i64> = refs.iter().filter_map(|r| r.in_library).collect();
        touched.push(id);
        touched.sort_unstable();
        touched.dedup();
        for t in touched {
            if let Ok(o) = self.db.paper(t) {
                self.write_note(&o).ok();
            }
        }
        Ok(refs)
    }

    /// What a paper's note shows besides the paper.
    pub fn note_context(&self, p: &Paper) -> Result<NoteContext> {
        let pair = |id: i64| self.db.paper(id).ok().map(|o| (o.key.clone(), o.display_title().to_string()));
        let mut cites: Vec<i64> = self.db.refs_of(p.id)?.into_iter().filter_map(|r| r.in_library).filter(|o| *o != p.id).collect();
        cites.dedup();
        Ok(NoteContext {
            links: self.db.links_of(p.id)?,
            highlights: self.db.highlights_of(p.id)?,
            cites: cites.into_iter().filter_map(pair).collect(),
            cited_by: self.db.cited_by(p.id)?.into_iter().filter_map(pair).collect(),
            figures: crate::figures::load(&self.figures_dir(&p.key)).unwrap_or_default(),
        })
    }

    /// A paper's note as Markdown.
    pub fn note_markdown(&self, p: &Paper) -> Result<String> {
        Ok(crate::note::note(p, &self.note_context(p)?))
    }

    /// Compare papers side by side with Claude, and save the comparison in `comparisons/`.
    /// Returns the Markdown and where it was saved.
    pub fn compare(&self, ids: &[i64], focus: &str) -> Result<(String, PathBuf)> {
        anyhow::ensure!(ids.len() >= 2, "Pick at least two papers to compare");
        let papers: Vec<Paper> = ids.iter().map(|id| self.db.paper(*id)).collect::<Result<_>>()?;
        if let Some(p) = papers.iter().find(|p| p.status != Status::Ready) {
            bail!("“{}” hasn't been read yet", p.display_title());
        }
        let pairs: Vec<(String, String)> = papers.iter().map(|p| (p.key.clone(), p.display_title().to_string())).collect();
        let md = self.agent()?.compare(&pairs, focus, &self.root)?;
        let path = self.save_comparison(&papers, focus, &md)?;
        Ok((md, path))
    }

    /// Save a comparison of `papers` in `comparisons/`. It replaces only one of the same papers with
    /// the same focus.
    pub fn save_comparison(&self, papers: &[Paper], focus: &str, md: &str) -> Result<PathBuf> {
        let mut name: String = papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>().join("-vs-");
        name.truncate(120);
        let of = format!("papers: [{}]", papers.iter().map(|p| p.key.as_str()).collect::<Vec<_>>().join(", "));
        let focus = one_line(focus);
        let focus = (!focus.is_empty()).then(|| format!("focus: \"{focus}\""));
        let same = |doc: &str| {
            let head = || doc.lines().skip(1).take_while(|l| *l != "---");
            head().any(|l| l == of) && head().find(|l| l.starts_with("focus: ")) == focus.as_deref()
        };
        let path = self.comparison_path(&name, same)?;
        let mut doc = format!("---\n{of}\ngenerated: {}\n", now());
        if let Some(f) = &focus {
            doc.push_str(&format!("{f}\n"));
        }
        doc.push_str(&format!("---\n\n# {}\n\n{md}\n", papers.iter().map(|p| format!("[[{}]]", p.key)).collect::<Vec<_>>().join(" vs ")));
        std::fs::write(&path, doc)?;
        Ok(path)
    }

    /// The saved comparisons, newest first.
    pub fn comparisons(&self) -> Vec<Comparison> {
        let Ok(dir) = std::fs::read_dir(self.root.join("comparisons")) else { return Vec::new() };
        let mut all: Vec<Comparison> = dir
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .filter_map(|p| Comparison::parse(&std::fs::read_to_string(&p).ok()?, p))
            .collect();
        all.sort_by(|a, b| b.generated.cmp(&a.generated).then_with(|| a.path.cmp(&b.path)));
        all
    }

    /// Delete the comparison of these papers with this focus. One that is gone already is fine.
    pub fn remove_comparison(&self, papers: &[String], focus: &str) -> Result<()> {
        let focus = one_line(focus);
        for c in self.comparisons().into_iter().filter(|c| c.papers == papers && c.focus == focus) {
            std::fs::remove_file(&c.path).with_context(|| format!("removing {}", c.path.display()))?;
        }
        Ok(())
    }

    /// Where a comparison called `name` goes: `name.md`, or `name-2.md` and so on where that is
    /// another one, which `same` tells from what a file says.
    pub(crate) fn comparison_path(&self, name: &str, same: impl Fn(&str) -> bool) -> Result<PathBuf> {
        free_path(&self.root.join("comparisons"), name, same)
    }

    /// Bring the index of the papers' own text in step with `text/`, wherever its files came from.
    /// Returns how many papers changed; with none, nothing is written.
    pub fn index_texts(&self) -> Result<usize> {
        let mut had = self.db.texts_indexed()?;
        let mut n = 0;
        for (id, key) in self.db.paper_keys()? {
            let was = had.remove(&id);
            let path = self.text_path(&key);
            let Some(stamp) = std::fs::metadata(&path).ok().and_then(|m| Some(format!("{}:{}", m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos(), m.len()))) else {
                if was.is_some() {
                    self.db.unindex_text(id)?;
                    n += 1;
                }
                continue;
            };
            if was.as_ref() == Some(&stamp) {
                continue;
            }
            // One removed or renamed just now is looked at the next time.
            let Ok(text) = std::fs::read(&path) else { continue };
            // The marks between pages are no words of the paper.
            let text: String = String::from_utf8_lossy(&text).lines().filter(|l| !l.starts_with("<!-- page ")).flat_map(|l| [l, "\n"]).collect();
            self.db.index_text(id, &text, &stamp)?;
            n += 1;
        }
        // Papers that an older Papyrus removed.
        for id in had.into_keys() {
            self.db.unindex_text(id)?;
            n += 1;
        }
        Ok(n)
    }

    /// Look for a paper by its title or authors, anywhere.
    pub fn find(&self, query: &str) -> Result<Vec<crate::fetch::Found>> {
        crate::fetch::Fetcher::new(Some(self.config.contact_email.clone())).find(query, 12)
    }

    /// The followed topics to look at now: not looked at for [`FEEDS_EVERY`], nor tried for
    /// [`FEEDS_RETRY`], so that a source that is down is not asked over and over.
    pub fn feeds_due(&self) -> Result<Vec<i64>> {
        let now = now();
        let mut due = Vec::new();
        for f in self.db.feeds()?.into_iter().filter(|f| f.checked_at.is_none_or(|t| now - t > FEEDS_EVERY)) {
            let tried: i64 = self.db.meta(&feed_tried(f.id))?.and_then(|t| t.parse().ok()).unwrap_or(0);
            // A clock put back must not hold it up.
            if !(0..FEEDS_RETRY).contains(&(now - tried)) {
                due.push(f.id);
            }
        }
        Ok(due)
    }

    /// Look for new papers for the topics that are due.
    pub fn check_due_feeds(&self) -> Result<usize> {
        self.check_these_feeds(&self.feeds_due()?)
    }

    /// Look for new papers for every feed (or one). Returns how many new ones were found.
    pub fn check_feeds(&self, only: Option<i64>) -> Result<usize> {
        match only {
            Some(id) => self.check_these_feeds(&[id]),
            None => self.check_these_feeds(&self.db.feeds()?.iter().map(|f| f.id).collect::<Vec<_>>()),
        }
    }

    fn check_these_feeds(&self, ids: &[i64]) -> Result<usize> {
        let fetcher = crate::fetch::Fetcher::new(Some(self.config.contact_email.clone()));
        let mut new = 0;
        let mut errors = Vec::new();
        for feed in self.db.feeds()?.into_iter().filter(|f| ids.contains(&f.id)) {
            self.db.set_meta(&feed_tried(feed.id), &now().to_string())?;
            let mut ok = false;
            for src in &feed.sources {
                let found = match src.as_str() {
                    "arxiv" => fetcher.search_arxiv(&feed.query, 25),
                    "preprints" | "pubmed" => fetcher.search_europepmc(&feed.query, src, 25),
                    s if s.starts_with("biorxiv:") => {
                        let subject = &s["biorxiv:".len()..];
                        // Since the last look (three days the first time), at most a week back.
                        let days = feed.checked_at.map_or(3, |t| ((crate::db::now() - t) / 86_400 + 1).clamp(1, 7));
                        fetcher.search_biorxiv_subject(subject, &crate::fetch::subject_feed_words(&feed.query, subject), days, 60)
                    }
                    _ => continue,
                };
                match found {
                    Ok(items) => {
                        ok = true;
                        for f in items {
                            let doi = f.ident.strip_prefix("arXiv:").map_or(f.ident.clone(), |a| format!("10.48550/arXiv.{a}"));
                            if self.db.find_by_doi(&doi)?.is_some() {
                                continue;
                            }
                            let item = crate::model::FeedItem {
                                feed_id: feed.id,
                                ident: f.ident,
                                title: f.title,
                                authors: f.authors,
                                date: f.date,
                                source: f.source,
                                abstract_: f.abstract_,
                                url: f.url,
                                ..Default::default()
                            };
                            if self.db.add_feed_item(&item)? {
                                new += 1;
                            }
                        }
                    }
                    Err(e) => errors.push(format!("{} ({src}): {e:#}", feed.query)),
                }
            }
            if ok {
                self.db.set_feed_checked(feed.id)?;
            }
        }
        if new == 0 && !errors.is_empty() {
            bail!("Couldn't check feeds: {}", errors.join("; "));
        }
        Ok(new)
    }

    /// The library's inbox: PDFs saved here are added and then removed from it, since the
    /// library keeps its own copy in `pdfs/`.
    pub fn inbox(&self) -> PathBuf {
        self.root.join("inbox")
    }

    /// Add every PDF in `dir` (and its subfolders) not taken in before. Files still being
    /// written (changed in the last few seconds) wait for the next look. With `consume`, a
    /// file that the library now holds is deleted from `dir`, as the inbox does; one that failed,
    /// or that was not kept, stays, so the person sees it. Returns the new papers' ids and the
    /// errors, by file.
    pub fn import_folder(&self, dir: &Path, consume: bool) -> Result<(Vec<i64>, Vec<String>)> {
        let mut added = Vec::new();
        let errors = self.take_in(dir, |path| {
            let (id, dup) = self.add(&path.to_string_lossy())?;
            if !dup {
                added.push(id);
            }
            if consume {
                if let Some(why) = self.not_kept(id, path)? {
                    bail!(why);
                }
                let _ = std::fs::remove_file(path);
            }
            Ok(())
        })?;
        Ok((added, errors))
    }

    /// Hand each PDF in `dir` (and its subfolders) that was not taken in before to `take`.
    /// Returns what went wrong, by file; a file that failed is not tried again until it changes.
    pub(crate) fn take_in(&self, dir: &Path, mut take: impl FnMut(&Path) -> Result<()>) -> Result<Vec<String>> {
        let mut errors = Vec::new();
        let mut stack = vec![(dir.to_path_buf(), 0)];
        let now_s = now();
        while let Some((d, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                let Ok(md) = e.metadata() else { continue };
                if md.is_dir() {
                    if depth < 4 && !e.file_name().to_string_lossy().starts_with('.') {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) {
                    continue;
                }
                let mtime = modified(&md);
                if now_s - mtime < 3 {
                    continue;
                }
                let key = path.display().to_string();
                if self.db.watch_seen(&key, md.len(), mtime)? {
                    continue;
                }
                if let Err(err) = take(&path) {
                    errors.push(format!("{}: {err:#}", path.display()));
                }
                self.db.mark_watch_seen(&key, md.len(), mtime)?;
            }
        }
        Ok(errors)
    }

    /// Rewrite every note (after renaming tags or collections).
    pub fn write_all_notes(&self) -> Result<()> {
        for p in self.db.papers()? {
            self.write_note(&p)?;
        }
        Ok(())
    }

    /// Remove a paper, its note, PDF and text, and refresh notes that linked to it.
    pub fn remove(&self, id: i64) -> Result<()> {
        let p = self.db.paper(id)?;
        let linked: Vec<i64> = self.db.links_of(id)?.into_iter().map(|l| l.other_id).collect();
        self.preserve_note(&p.key)?;
        self.db.delete(id)?;
        let _ = std::fs::remove_file(self.note_path(&p.key));
        let _ = std::fs::remove_file(self.text_path(&p.key));
        let _ = std::fs::remove_dir_all(self.figures_dir(&p.key));
        if let Some(pdf) = self.pdf_path(&p) {
            let _ = std::fs::remove_file(pdf);
        }
        for o in linked {
            if let Ok(o) = self.db.paper(o) {
                self.write_note(&o).ok();
            }
        }
        Ok(())
    }

    /// Ask the library a question.
    pub fn ask(&self, question: &str) -> Result<String> {
        if self.db.papers()?.iter().all(|p| p.status != Status::Ready) {
            bail!("The library has no summarized papers yet");
        }
        let agent = self.agent()?;
        // A home base has no app that keeps the index in step. Without it, titles and readings do.
        let _ = self.index_texts();
        agent.ask(question, &self.catalog(&crate::answers::about(question), None)?, &self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_font_defaults_for_older_settings_and_round_trips() {
        let mut config: Config = serde_json::from_str(r#"{"library":"papers"}"#).unwrap();
        assert_eq!(config.prose_font, ProseFont::IbmPlexSans);
        config.prose_font = ProseFont::OpenMono;
        let saved = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&saved).unwrap(), config);
    }

    /// A real one-page PDF whose text is `line`.
    fn pdf_saying(line: &str) -> Vec<u8> {
        let stream = format!("BT /F1 12 Tf 72 720 Td ({line}) Tj ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    fn lib(name: &str) -> Library {
        let root = std::env::temp_dir().join(format!("papyrus-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["pdfs", "notes", "text", "comparisons"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Library { db: crate::db::Db::open(&root.join("l.db")).unwrap(), root, config: Config::default() }
    }

    #[test]
    fn a_search_covers_the_papers_own_text() {
        let lib = lib("texts");
        let add = |key: &str, title: &str, text: &str| {
            std::fs::write(lib.text_path(key), text).unwrap();
            lib.db.insert(&Paper { key: key.into(), title: title.into(), ..Paper::default() }).unwrap()
        };
        let found = |q: &str| lib.db.search(q).unwrap().iter().map(|h| (h.id, h.in_text)).collect::<Vec<_>>();
        let cattle = add("a", "Rewilded cattle", "<!-- page 1 -->\nSamples went to Lethbridge.\n<!-- page 2 -->\nThen home.");
        let title = add("b", "Lethbridge soils", "Nothing of note.");
        assert_eq!(lib.index_texts().unwrap(), 2);
        assert_eq!(lib.index_texts().unwrap(), 0, "nothing changed");
        assert_eq!(found("lethbridge"), [(title, false), (cattle, true)], "a title goes first");
        assert_eq!(found("cattle lethbridge"), [(cattle, true)], "one word in the title, one in the text");
        assert_eq!(found("lethbridge nothing cattle"), []);
        assert_eq!(found("page"), [], "the marks between pages are not text");
        assert_eq!(found(" - "), []);

        // An edit of the record leaves the text's index alone.
        lib.db.add_tag(cattle, "grazing", false).unwrap();
        assert_eq!(found("grazing lethbridge"), [(cattle, true)]);
        std::fs::write(lib.text_path("a"), "Read again, from another PDF.").unwrap();
        std::fs::remove_file(lib.text_path("b")).unwrap();
        assert_eq!(lib.index_texts().unwrap(), 2);
        assert_eq!((found("lethbridge"), found("another pdf"), found("note")), (vec![(title, false)], vec![(cattle, true)], vec![]));

        lib.remove(cattle).unwrap();
        assert_eq!(found("another"), []);
        assert_eq!(lib.index_texts().unwrap(), 0);
        std::fs::remove_dir_all(&lib.root).unwrap();
    }

    #[test]
    fn external_notes_survive_regeneration_and_removal() {
        let lib = lib("external-notes");
        let id = lib.db.insert(&Paper { key: "study".into(), ..Paper::default() }).unwrap();
        let path = lib.note_path("study");
        let recovered = lib.root.join("notes/recovered/study");
        lib.edit_notes(id, None, "first").unwrap();
        lib.edit_notes(id, None, "second").unwrap();
        assert!(!recovered.exists(), "normal edits do not create copies");
        let edited = std::fs::read_to_string(&path).unwrap().replace("second", "edited in Obsidian");
        std::fs::write(&path, &edited).unwrap();
        lib.edit_notes(id, None, "third").unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("third"));
        let copies = || std::fs::read_dir(&recovered).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect::<Vec<_>>();
        assert_eq!(copies(), [edited]);
        std::fs::write(&path, "legacy note").unwrap();
        lib.remove(id).unwrap();
        assert!(copies().contains(&"legacy note".to_string()));
    }

    #[test]
    fn failed_recovery_leaves_the_external_file_in_place() {
        let lib = lib("blocked-recovery");
        let id = lib.db.insert(&Paper { key: "study".into(), ..Paper::default() }).unwrap();
        let path = lib.note_path("study");
        std::fs::write(&path, "my text").unwrap();
        std::fs::write(lib.root.join("notes/recovered"), "not a directory").unwrap();
        assert!(lib.write_note(&lib.db.paper(id).unwrap()).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "my text");
    }

    #[test]
    fn restore_keeps_both_readings_when_busy_or_a_write_fails() {
        let lib = lib("restore");
        let reading = |text: &str| Summary { tldr: text.into(), tags: vec![text.into()], ..Summary::default() };
        let id = lib.db.insert(&Paper { key: "test".into(), status: Status::Summarizing, summary: Some(reading("current")), ..Paper::default() }).unwrap();
        lib.db.push_summary_version(id, &reading("earlier")).unwrap();
        let version = lib.db.summary_versions(id).unwrap()[0].id;
        assert!(lib.restore_summary(version, id).is_err());
        lib.db.set_status(id, Status::Ready, None).unwrap();

        // Fail after history and tags have changed but before the new reading is filed.
        let db = rusqlite::Connection::open(lib.root.join("l.db")).unwrap();
        db.execute_batch("CREATE TRIGGER stop_restore BEFORE UPDATE OF summary ON papers BEGIN SELECT RAISE(ABORT, 'stop'); END").unwrap();
        assert!(lib.restore_summary(version, id).is_err());
        let history = lib.db.summary_versions(id).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].id, version);
        assert!(lib.db.tags_of(id).unwrap().is_empty());
        assert_eq!(lib.db.paper(id).unwrap().summary.unwrap().tldr, "current");
        assert!(!lib.note_path("test").exists());

        db.execute_batch("DROP TRIGGER stop_restore").unwrap();
        lib.restore_summary(version, id).unwrap();
        assert_eq!(lib.db.paper(id).unwrap().summary.unwrap().tldr, "earlier");
        assert_eq!(lib.db.summary_versions(id).unwrap()[0].summary.tldr, "current");
        assert_eq!(lib.db.search("earlier").unwrap()[0].id, id);
        assert!(lib.note_path("test").is_file());
    }

    #[test]
    fn settings_with_a_slip_in_them_are_an_error() {
        let lib = lib("settings");
        let file = lib.root.join("config.json");
        assert_eq!(Config::read_from(&file).unwrap().library, "", "none yet");
        std::fs::write(&file, r#"{"library": "~/Elsewhere",}"#).unwrap();
        let e = Config::read_from(&file).unwrap_err().to_string();
        assert!(e.contains("config.json can't be read") && e.contains("line 1"), "{e}");
        std::fs::write(&file, r#"{"library": "~/Elsewhere"}"#).unwrap();
        assert_eq!(Config::read_from(&file).unwrap().library, "~/Elsewhere");
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn a_comparison_replaces_only_the_same_one() {
        let lib = lib("compare");
        let of = |keys: &[&str]| keys.iter().map(|k| Paper { key: k.to_string(), ..Paper::default() }).collect::<Vec<_>>();
        let two = of(&["a2020x", "b2021y"]);
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        let plain = lib.save_comparison(&two, "", "First.").unwrap();
        let methods = lib.save_comparison(&two, "the \"methods\"\nused", "Second.").unwrap();
        let data = lib.save_comparison(&two, "data", "Third.").unwrap();
        assert!(read(&plain).contains("First.") && read(&methods).contains("Second.") && read(&data).contains("Third."));
        assert!(plain.ends_with("a2020x-vs-b2021y.md") && methods.ends_with("a2020x-vs-b2021y-2.md"));
        // The same question again.
        assert_eq!(lib.save_comparison(&two, " the \"methods\" used", "Again.").unwrap(), methods);
        assert!(read(&methods).contains("Again.") && read(&plain).contains("First."));
        // Many papers, whose names are cut to the same one.
        let long: Vec<String> = (0..12).map(|n| format!("someone{n}averylongkey")).collect();
        let mut keys: Vec<&str> = long.iter().map(String::as_str).collect();
        let all = lib.save_comparison(&of(&keys), "", "All.").unwrap();
        keys.pop();
        assert_ne!(lib.save_comparison(&of(&keys), "", "Fewer.").unwrap(), all);
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn saved_comparisons_are_listed_and_deleted_one_by_one() {
        let lib = lib("comparisons");
        let two: Vec<Paper> = ["a2020x", "b2021y"].iter().map(|k| Paper { key: k.to_string(), ..Paper::default() }).collect();
        lib.save_comparison(&two, "", "## Designs\n\nThe same.").unwrap();
        lib.save_comparison(&two, "the \"methods\"\nused", "Second.").unwrap();
        // The person's own file is neither listed nor touched.
        let own = lib.root.join("comparisons/mine.md");
        std::fs::write(&own, "My thoughts").unwrap();

        let all = lib.comparisons();
        assert_eq!(all.len(), 2);
        let plain = all.iter().find(|c| c.focus.is_empty()).unwrap();
        assert_eq!((plain.papers.join(" "), plain.text.as_str()), ("a2020x b2021y".into(), "## Designs\n\nThe same."));
        assert!(plain.generated > 0);

        lib.remove_comparison(&["b2021y".into(), "a2020x".into()], "").unwrap();
        assert_eq!(lib.comparisons().len(), 2, "not the same ones");
        lib.remove_comparison(&plain.papers, "the \"methods\" used").unwrap();
        let left = lib.comparisons();
        assert_eq!((left.len(), left[0].focus.as_str()), (1, ""));
        lib.remove_comparison(&plain.papers, "").unwrap();
        lib.remove_comparison(&plain.papers, "").unwrap();
        assert!(lib.comparisons().is_empty() && own.exists());
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn a_topic_that_failed_waits_before_the_next_try() {
        let lib = lib("topics");
        let id = lib.db.add_feed("rna", &["arxiv".into()]).unwrap();
        assert_eq!(lib.feeds_due().unwrap(), vec![id]);
        let tried = |ago: i64| lib.db.set_meta(&feed_tried(id), &(now() - ago).to_string()).unwrap();
        tried(60);
        assert!(lib.feeds_due().unwrap().is_empty(), "just tried");
        tried(FEEDS_RETRY + 1);
        assert_eq!(lib.feeds_due().unwrap(), vec![id]);
        tried(-9999);
        assert_eq!(lib.feeds_due().unwrap(), vec![id], "the clock was put back");
        lib.db.set_feed_checked(id).unwrap();
        assert!(lib.feeds_due().unwrap().is_empty(), "looked at");
        tried(60);
        lib.db.set_feeds_due().unwrap();
        assert_eq!(lib.feeds_due().unwrap(), vec![id], "asked for");
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn attaching_never_replaces_a_failed_papers_original() {
        let lib = lib("attach");
        let id = lib.db.insert(&Paper { key: "original".into(), status: Status::NeedsPdf, ..Paper::default() }).unwrap();
        let incoming = lib.root.join("incoming.pdf");
        std::fs::write(&incoming, b"not a PDF").unwrap();
        assert!(lib.attach_pdf(id, &incoming).is_err());
        assert!(lib.db.paper(id).unwrap().pdf.is_none());

        let original = pdf_saying("Original");
        std::fs::write(&incoming, &original).unwrap();
        lib.attach_pdf(id, &incoming).unwrap();
        let saved = lib.pdf_path(&lib.db.paper(id).unwrap()).unwrap();
        lib.attach_pdf(id, &saved).unwrap();
        lib.db.set_status(id, Status::Failed, Some("reader unavailable")).unwrap();
        std::fs::write(&incoming, pdf_saying("Unrelated")).unwrap();
        assert!(lib.attach_pdf(id, &incoming).unwrap_err().is::<PdfConflict>());
        assert_eq!(std::fs::read(saved).unwrap(), original);
        assert_eq!(lib.db.paper(id).unwrap().status, Status::Failed);
        assert_eq!(lib.db.find_by_hash(&content_hash(&original)).unwrap().unwrap().id, id);
    }

    #[test]
    fn a_pdf_finds_the_paper_waiting_for_it() {
        let dir = std::env::temp_dir().join(format!("papyrus-wait-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lib = Library { db: crate::db::Db::open(&dir.join("l.db")).unwrap(), root: dir.clone(), config: Config::default() };
        for d in ["pdfs", "notes", "text"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let id = lib.db.insert(&Paper { key: "doe2024paper".into(), doi: Some("10.1234/waiting.5".into()), status: Status::NeedsPdf, ..Paper::default() }).unwrap();
        let file = dir.join("download.pdf");
        std::fs::write(&file, pdf_saying("Journal of Tests. doi:10.1234/waiting.5")).unwrap();
        assert_eq!(crate::extract::pdf_dois(&file), ["10.1234/waiting.5"]);
        // It goes to that paper, to be read.
        assert_eq!(lib.add(file.to_str().unwrap()).unwrap(), (id, false));
        let p = lib.db.paper(id).unwrap();
        assert_eq!((p.status, p.pdf.as_deref()), (Status::Queued, Some("pdfs/doe2024paper.pdf")));
        assert_eq!(lib.db.papers().unwrap().len(), 1);
        // A paper imported unread stays unread.
        let id2 = lib.db.insert(&Paper { key: "roe2024other".into(), doi: Some("10.1234/later.6".into()), status: Status::Unread, ..Paper::default() }).unwrap();
        std::fs::write(&file, pdf_saying("doi:10.1234/later.6")).unwrap();
        assert_eq!(lib.add(file.to_str().unwrap()).unwrap(), (id2, true));
        assert_eq!(lib.db.paper(id2).unwrap().status, Status::Unread);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A library in a folder of its own, that reads no settings.
    fn throwaway(name: &str) -> Library {
        let dir = std::env::temp_dir().join(format!("papyrus-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["pdfs", "notes", "text", "inbox"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        Library { db: crate::db::Db::open(&dir.join("l.db")).unwrap(), root: dir, config: Config::default() }
    }

    #[test]
    fn the_inbox_keeps_a_pdf_the_library_does_not() {
        let lib = throwaway("supplement");
        let main = lib.root.join("main.pdf");
        std::fs::write(&main, pdf_saying("The article. doi:10.1234/abc.5")).unwrap();
        let (id, _) = lib.add(main.to_str().unwrap()).unwrap();
        let mut p = lib.db.paper(id).unwrap();
        p.doi = Some("10.1234/abc.5".into());
        lib.db.update(&p).unwrap();
        let inbox = |name: &str, line: &str| {
            let path = lib.inbox().join(name);
            std::fs::write(&path, pdf_saying(line)).unwrap();
            let f = std::fs::File::options().write(true).open(&path).unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
            path
        };
        let supplement = inbox("supplement.pdf", "Supplementary tables. doi:10.1234/abc.5");
        let again = inbox("again.pdf", "The article. doi:10.1234/abc.5");
        let (added, errors) = lib.import_folder(&lib.inbox(), true).unwrap();
        assert!(added.is_empty() && errors.len() == 1 && errors[0].contains("supplement.pdf: It gives the DOI of"), "{errors:?}");
        assert!(supplement.exists() && !again.exists(), "only the copy goes");
        assert_eq!(lib.import_folder(&lib.inbox(), true).unwrap(), (vec![], vec![]), "said once");
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn papers_added_at_the_same_moment_keep_apart() {
        let lib = throwaway("at-once");
        for i in 0..60 {
            lib.add(&format!("10.1234/abc.{i}")).unwrap();
        }
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let (root, config) = (lib.root.clone(), Config::default());
                std::thread::spawn(move || {
                    let lib = Library { db: crate::db::Db::open(&root.join("l.db")).unwrap(), root, config };
                    for i in 0..10 {
                        let file = lib.root.join(format!("{t}-{i}.pdf"));
                        std::fs::write(&file, pdf_saying(&format!("Paper {i} of {t}"))).unwrap();
                        let (id, here) = lib.add(file.to_str().unwrap()).unwrap();
                        assert!(!here && lib.holds(id, &file).unwrap(), "paper {i} of {t} has its own PDF");
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(lib.db.paper_count().unwrap(), 100);
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn only_a_key_given_when_adding_is_replaced() {
        for key in ["new-0123456789abcdef", "new123456", "new123456b", "new123456-1790000000"] {
            assert!(is_provisional(key), "{key}");
        }
        for key in ["newman2020single", "newton1999", "new2020single", "love2014moderated", "newborn"] {
            assert!(!is_provisional(key), "{key}");
        }
    }

    #[test]
    fn library_access_links() {
        let mut c = Config::default();
        assert_eq!(c.through_library("10.1/x"), None);
        c.library_proxy = "https://login.ezproxy.uni.edu/login?url=".into();
        assert_eq!(c.through_library("10.1/x").as_deref(), Some("https://login.ezproxy.uni.edu/login?url=https://doi.org/10.1/x"));
        c.library_proxy = "https://go.uni.edu/?target={url}&x=1".into();
        assert_eq!(c.through_library("10.1/x").as_deref(), Some("https://go.uni.edu/?target=https://doi.org/10.1/x&x=1"));
    }

    #[test]
    fn citekeys_read_well() {
        assert_eq!(citekey(&["Jennifer A. Doudna".into()], Some(2012), "A Programmable Dual-RNA–Guided DNA Endonuclease"), "doudna2012programmable");
        assert_eq!(citekey(&["José Núñez".into()], None, "On the origin"), "nunezorigin");
        assert_eq!(citekey(&[], Some(2020), "The Genome"), "anon2020genome");
    }

    #[test]
    fn local_pdfs_are_copied_in_and_dois_deduplicated() {
        let dir = std::env::temp_dir().join(format!("papyrus-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // SAFETY: the only test touching the environment.
        unsafe { std::env::set_var("PAPYRUS_CONFIG", dir.join("config.json")) };
        let lib = Library::open(&dir).unwrap();
        let (a, dup) = lib.add("10.1038/nature12373").unwrap();
        assert!(!dup);
        assert_eq!(lib.add("https://doi.org/10.1038/nature12373").unwrap(), (a, true));
        let pdf = dir.join("in.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 fake").unwrap();
        let (b, _) = lib.add(pdf.to_str().unwrap()).unwrap();
        let p = lib.db.paper(b).unwrap();
        assert!(lib.pdf_path(&p).is_some());
        assert_eq!(p.title, "in");
        lib.remove(b).unwrap();
        assert!(lib.db.papers().unwrap().iter().all(|p| p.id != b));

        // The inbox is emptied as it is read; a folder of the person's own is only copied from.
        let old = |path: &Path, body: &[u8]| {
            std::fs::write(path, body).unwrap();
            let f = std::fs::File::options().write(true).open(path).unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
        };
        let inboxed = lib.inbox().join("a.pdf");
        old(&inboxed, b"%PDF-1.4 inbox");
        let (ids, errors) = lib.import_folder(&lib.inbox(), true).unwrap();
        assert_eq!((ids.len(), errors.len()), (1, 0));
        assert!(!inboxed.exists());
        assert!(lib.pdf_path(&lib.db.paper(ids[0]).unwrap()).is_some());
        let own = dir.join("downloads");
        std::fs::create_dir_all(&own).unwrap();
        old(&own.join("b.pdf"), b"%PDF-1.4 downloads");
        let (ids, _) = lib.import_folder(&own, false).unwrap();
        assert_eq!(ids.len(), 1);
        assert!(own.join("b.pdf").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_doi_another_paper_has_links_the_two() {
        use std::os::unix::fs::PermissionsExt;
        let mut lib = throwaway("same-doi");
        let first = lib.db.insert(&Paper { key: "a2020".into(), doi: Some("10.1234/abc.5".into()), title: "A".into(), status: Status::Ready, ..Paper::default() }).unwrap();
        let reply = serde_json::json!({ "structured_output": { "title": "Preprint of A", "authors": ["Ann Lee"], "year": 2020, "doi": "10.1234/abc.5", "tldr": "t", "summary": "s" } });
        let exe = lib.root.join("claude");
        std::fs::write(&exe, format!("#!/bin/sh\ncat > /dev/null\ncat <<'EOF'\n{reply}\nEOF\n")).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        lib.config.claude_path = exe.display().to_string();
        let rel = "pdfs/new-1.pdf".to_string();
        std::fs::write(lib.root.join(&rel), "%PDF-").unwrap();
        let id = lib.db.insert(&Paper { key: "new-1".into(), title: "scan".into(), source: Some("local".into()), pdf: Some(rel), ..Paper::default() }).unwrap();

        let mut p = lib.db.paper(id).unwrap();
        lib.read_text(&mut p, "A scan with no DOI printed.", &lib.agent().unwrap(), &mut |_, _| {}).unwrap();
        let p = lib.db.paper(id).unwrap();
        assert_eq!((p.status, p.doi.as_deref(), p.title.as_str()), (Status::Ready, None, "Preprint of A"));
        assert!(!is_provisional(&p.key) && lib.pdf_path(&p).is_some(), "{p:?}");
        let links = lib.db.links_of(id).unwrap();
        assert_eq!(links.iter().map(|l| (l.other_id, l.relation.as_str())).collect::<Vec<_>>(), [(first, "same-work")]);
        let _ = std::fs::remove_dir_all(&lib.root);
    }

    #[test]
    fn files_stay_put_when_a_new_key_cannot_be_saved() {
        let lib = throwaway("rekey-fails");
        lib.db.insert(&Paper { key: "taken".into(), title: "T".into(), ..Paper::default() }).unwrap();
        std::fs::write(lib.root.join("pdfs/a.pdf"), "%PDF-").unwrap();
        let id = lib.db.insert(&Paper { key: "a".into(), title: "A".into(), pdf: Some("pdfs/a.pdf".into()), ..Paper::default() }).unwrap();
        let mut p = lib.db.paper(id).unwrap();
        assert!(lib.change_key(&mut p, "taken".into()).is_err());
        assert!(p.key == "a" && lib.pdf_path(&lib.db.paper(id).unwrap()).is_some());
        let _ = std::fs::remove_dir_all(&lib.root);
    }
}
