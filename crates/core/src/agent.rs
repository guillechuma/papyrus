//! The reading agent: a coding-agent harness run headless with the person's own login: Claude Code
//! (`claude -p`), pi (`pi --mode json`) or Codex (`codex exec`). Summaries come back as JSON matching
//! [`summary_schema`]; questions about the library are answered by an agent that may read (only
//! read) the library's notes.

use crate::model::Summary;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The program that reads papers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Harness {
    /// Claude Code, `claude -p`.
    #[default]
    Claude,
    /// pi, `pi --mode json`: any provider pi is signed in to.
    Pi,
    /// Codex, `codex exec`.
    Codex,
}

impl Harness {
    pub const ALL: [Harness; 3] = [Harness::Claude, Harness::Pi, Harness::Codex];

    /// From the settings' `harness` value; anything unknown is Claude Code.
    pub fn parse(s: &str) -> Harness {
        match s.trim() {
            "pi" => Harness::Pi,
            "codex" => Harness::Codex,
            _ => Harness::Claude,
        }
    }

    /// The settings' value.
    pub fn as_str(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Pi => "pi",
            Harness::Codex => "codex",
        }
    }

    /// The reader's name, as people see it: "Claude is reading…", "pi is reading…".
    pub fn name(self) -> &'static str {
        match self {
            Harness::Claude => "Claude",
            Harness::Pi => "pi",
            Harness::Codex => "Codex",
        }
    }

    /// The program's name, as people see it in Settings.
    pub fn program(self) -> &'static str {
        match self {
            Harness::Claude => "Claude Code",
            Harness::Pi => "pi",
            Harness::Codex => "Codex",
        }
    }

    /// The command's name, which is also the settings' value.
    pub fn exe(self) -> &'static str {
        self.as_str()
    }

    /// Where installers put it: under the home folder, or for Homebrew where it says.
    fn usual_places(self) -> &'static [&'static str] {
        match self {
            Harness::Claude => &[".local/bin/claude", ".claude/local/claude", ".npm-global/bin/claude", ".bun/bin/claude"],
            Harness::Pi => &[".local/bin/pi", ".pi/agent/bin/pi", ".local/share/mise/shims/pi", ".npm-global/bin/pi", ".bun/bin/pi"],
            Harness::Codex => &[".local/bin/codex", ".npm-global/bin/codex", ".bun/bin/codex", "/opt/homebrew/bin/codex", "/usr/local/bin/codex"],
        }
    }
}

/// A reader as people see it: "Claude (opus, medium effort)", "pi (its default model, high thinking)".
pub fn describe(harness: Harness, model: &str, effort: &str) -> String {
    let model = if model.trim().is_empty() { "its default model".to_string() } else { model_name(model) };
    match harness {
        Harness::Claude => format!("Claude ({model}, {effort} effort)"),
        Harness::Pi | Harness::Codex => format!("{} ({model}, {effort} thinking)", harness.name()),
    }
}

/// A family of Claude models.
pub struct Family {
    /// What Claude Code calls its latest one: `opus`.
    pub alias: &'static str,
    pub name: &'static str,
    /// Those it can be asked for by number, newest first.
    pub versions: &'static [&'static str],
}

/// The Claude models to choose from. A family's alias goes on to newer ones by itself.
pub const FAMILIES: [Family; 3] = [
    Family { alias: "opus", name: "Opus", versions: &["5.6", "5.5"] },
    Family { alias: "sonnet", name: "Sonnet", versions: &["5.6", "5.5"] },
    Family { alias: "haiku", name: "Haiku", versions: &["5.5"] },
];

impl Family {
    /// A version's model id: `claude-opus-5-6`.
    pub fn id(&self, version: &str) -> String {
        format!("claude-{}-{}", self.alias, version.replace('.', "-"))
    }
}

/// A Claude model as its family's place in [`FAMILIES`] and its version (`None` for the latest).
/// Nothing for one written another way.
pub fn model_parts(model: &str) -> Option<(usize, Option<String>)> {
    let model = model.trim();
    if let Some(i) = FAMILIES.iter().position(|f| f.alias == model) {
        return Some((i, None));
    }
    let (family, version) = model.strip_prefix("claude-")?.split_once('-')?;
    let i = FAMILIES.iter().position(|f| f.alias == family)?;
    let mut parts: Vec<&str> = version.split('-').collect();
    // A release's date.
    if parts.len() > 1 && parts.last().is_some_and(|p| p.len() == 8) {
        parts.pop();
    }
    let number = parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    number.then(|| (i, Some(parts.join("."))))
}

/// A model as people call it: "Opus 5.6", "latest Opus", or as it is written.
pub fn model_name(model: &str) -> String {
    match model_parts(model) {
        Some((i, Some(v))) => format!("{} {v}", FAMILIES[i].name),
        Some((i, None)) => format!("latest {}", FAMILIES[i].name),
        None => model.trim().to_string(),
    }
}

/// Find a harness's executable: the configured path, then `PATH`, then usual install places.
pub fn find_harness(harness: Harness, configured: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = configured.map(str::trim).filter(|p| !p.is_empty()) {
        return Some(crate::expand(p));
    }
    let names: &[String] = &if cfg!(windows) { vec![format!("{}.exe", harness.exe()), format!("{}.cmd", harness.exe())] } else { vec![harness.exe().to_string()] };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if let Some(p) = names.iter().map(|n| dir.join(n)).find(|p| p.is_file()) {
                return Some(p);
            }
        }
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    harness.usual_places().iter().map(|p| home.join(p)).find(|p| p.is_file())
}

/// Find the `claude` executable: the configured path, then `PATH`, then usual install places.
pub fn find_claude(configured: Option<&str>) -> Option<PathBuf> {
    find_harness(Harness::Claude, configured)
}

fn str_list(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}

pub fn summary_schema() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    json!({
        "type": "object",
        "properties": {
            "title": s("Exact paper title"),
            "authors": str_list("Authors in order, 'Given Family'"),
            "year": { "type": ["integer", "null"] },
            "venue": s("Journal, conference or preprint server"),
            "doi": s("DOI if printed in the paper, else empty"),
            "paper_type": { "type": "string", "enum": ["original research", "review", "systematic review / meta-analysis", "methods / resource", "preprint", "perspective / commentary", "clinical trial", "case report", "other"] },
            "field": s("Field and subfield, e.g. 'Genomics / plant transcriptomics'"),
            "tldr": s("One or two plain sentences: what they did and what they found"),
            "research_question": s("The question or hypothesis, one or two sentences"),
            "summary": s("A 2-4 paragraph Markdown summary for a scientist outside the subfield: background, approach, main results, takeaway"),
            "key_findings": {
                "type": "array",
                "description": "3-8 most important findings, most important first",
                "items": { "type": "object", "properties": {
                    "finding": s("The finding, one sentence, specific (numbers where they matter)"),
                    "evidence": s("What supports it: experiment, figure/table, statistic"),
                    "excerpt": s("One verbatim passage of 5–30 words supporting the finding from the first PDF page cited in evidence. No quotation marks, ellipses or citation. Empty string if unavailable or no page is cited.")
                }, "required": ["finding", "evidence", "excerpt"] }
            },
            "methods": {
                "type": "object",
                "properties": {
                    "overview": s("Markdown: how the study was done, step by step, enough to judge it"),
                    "study_design": s("Design: e.g. randomized controlled, cohort, in vitro, computational benchmark"),
                    "techniques": str_list("Experimental and computational techniques"),
                    "datasets": str_list("Datasets used or produced, with accession numbers when given"),
                    "organisms_or_systems": str_list("Organisms, cell lines, populations or systems studied"),
                    "sample_size": s("Sample sizes / replicates"),
                    "statistics": s("Statistical methods and key thresholds"),
                    "software": str_list("Software, packages, models with versions if given"),
                    "data_code_availability": s("Where data and code are available. Give every accession or project number exactly as printed (SRA, ENA, BioProject, GEO, ArrayExpress, EGA, dbGaP, PRIDE…) with what it holds, and full web addresses. 'not stated' when the paper doesn't say")
                },
                "required": ["overview", "study_design", "techniques", "datasets", "organisms_or_systems", "sample_size", "statistics", "software", "data_code_availability"]
            },
            "code": str_list("Web addresses, exactly as printed, of the code THIS paper releases: its repository (GitHub, GitLab, Zenodo…) or, without one, its software's home page. Not tools by others that it only uses. Empty when it gives none"),
            "results": s("Markdown: the results in more detail, by section or experiment"),
            "key_numbers": {
                "type": "array",
                "description": "Up to 8 quantitative results worth remembering",
                "items": { "type": "object", "properties": { "value": s("The number with units / CI / p"), "meaning": s("What it measures") }, "required": ["value", "meaning"] }
            },
            "equations": {
                "type": "array",
                "description": "Up to 6 equations central to the method or model, as the paper defines them; empty when the paper has none that matter",
                "items": { "type": "object", "properties": {
                    "latex": s("The equation in LaTeX math, without surrounding $ signs, e.g. K_{ij} \\sim \\mathrm{NB}(\\mu_{ij}, \\alpha_i)"),
                    "meaning": s("What it says and what each symbol is, in plain words; inline symbols in $...$")
                }, "required": ["latex", "meaning"] }
            },
            "conclusions": s("The authors' conclusions"),
            "strengths": str_list("Methodological strengths"),
            "limitations": str_list("Limitations: stated by the authors and ones you see"),
            "future_directions": str_list("Open questions and next steps"),
            "significance": s("Why it matters and for whom; how it moves the field"),
            "glossary": {
                "type": "array",
                "description": "Up to 8 specialised terms a reader may not know",
                "items": { "type": "object", "properties": { "term": s(""), "definition": s("") }, "required": ["term", "definition"] }
            },
            "tags": str_list("4-10 topic tags, lowercase-hyphenated. Reuse the library's existing tags whenever one fits; add new ones only for real gaps. Mix: field, organism/system, technique, topic"),
            "related": {
                "type": "array",
                "description": "Papers ALREADY IN THE LIBRARY (by key) that this paper genuinely relates to. Empty if none. Read each relation as: THIS paper <relation> the listed paper (e.g. a 2014 method that improves on a 2010 one 'extends' it; the 2010 paper read later would say 'extended-by').",
                "items": { "type": "object", "properties": {
                    "key": s("Citation key from the library list"),
                    "relation": { "type": "string", "enum": ["builds-on", "extends", "extended-by", "supports", "contradicts", "same-method", "same-dataset", "same-topic", "compares-with", "reviews", "reviewed-by"] },
                    "note": s("One sentence on how this paper relates to the listed one")
                }, "required": ["key", "relation", "note"] }
            }
        },
        "required": ["title", "authors", "year", "venue", "doi", "paper_type", "field", "tldr", "research_question", "summary", "key_findings", "methods", "code", "results", "key_numbers", "equations", "conclusions", "strengths", "limitations", "future_directions", "significance", "glossary", "tags", "related"]
    })
}

const SUMMARY_SYSTEM: &str = "You are a meticulous senior scientist who reads papers for a research group and writes \
structured digests of them. Be accurate and specific: report numbers, effect sizes, sample sizes and statistics as \
written; never invent results, datasets or citations. When the text is ambiguous or a detail is missing, say so. \
Judge the work critically but fairly. Write for a scientist who is smart but outside the subfield. \
Write mathematics as LaTeX: inline as $...$ and display equations as $$...$$ on their own lines; never put a bare $ \
before a number (write USD 5, not a dollar sign). Write each LaTeX command with a single backslash, \
as in $\\alpha_0 \\approx 1/\\bar\\mu$.";

/// The most papers of the library named to a reader, for a paper's links and for a question.
const LINKABLE: usize = 400;
const LISTED: usize = 600;

/// Everything the agent sees besides the paper.
pub struct LibraryContext {
    /// `(tag, count)` pairs already in use.
    pub tags: Vec<(String, usize)>,
    /// One line per paper already in the library: `key | year | title | tags | tldr`.
    pub catalog: Vec<String>,
}

pub struct Agent {
    pub harness: Harness,
    /// The harness's executable.
    pub exe: PathBuf,
    /// Model alias or id; empty lets the harness choose (pi's own default model).
    pub model: String,
    /// Thinking effort: low, medium, high, xhigh, max.
    pub effort: String,
}

/// The tools a run may use. Every set only reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tools {
    None,
    /// Read files: the figures.
    Read,
    /// Read, search and list the library's files.
    Library,
}

/// The system prompt: in place of the harness's own, or added to it.
#[derive(Clone, Copy)]
enum System<'a> {
    Replace(&'a str),
    Append(&'a str),
}

/// One headless run of the harness.
#[derive(Clone, Copy)]
struct Request<'a> {
    cwd: &'a Path,
    system: System<'a>,
    tools: Tools,
    /// A JSON schema the reply must match, for a harness that enforces one (Claude Code).
    schema: Option<&'a str>,
}

/// What a run produced.
#[derive(Debug)]
struct Reply {
    /// The final answer's text.
    text: String,
    /// The reply already parsed against the request's schema, when the harness did that.
    structured: Option<Value>,
    /// The model that wrote the answer, when the harness says.
    model: Option<String>,
}

/// The tail of a prompt that asks for one JSON object following `schema`, for a harness with no
/// structured output, or after Claude Code's gave up.
fn json_instructions(schema: &str) -> String {
    format!(
        "\n\n## Output\nReply with one JSON object only (no prose, no code fence) that follows this JSON schema. \
         It is JSON, so each backslash in a string is escaped once: LaTeX \\frac{{a}}{{b}} is written \"\\\\frac{{a}}{{b}}\" inside it.\n{schema}"
    )
}

/// Whether a parsed reply is a summary at all (a model may answer with some other JSON).
fn looks_like_summary(v: &Value) -> bool {
    v.get("tldr").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty())
}

/// Parse a JSON object from model text: strips a code fence, and when that fails, doubles
/// backslashes that start LaTeX commands (`\frac`, `\beta`, `\nu`…) which the model left single.
pub fn parse_json_lenient(text: &str) -> Option<Value> {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).map_or(t, |r| r.trim_end().trim_end_matches("```")).trim();
    let t = match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => &t[a..=b],
        _ => t,
    };
    // Repair first: `\frac` or `\beta` left single parses as JSON too (a form feed, a
    // backspace), so a parse that succeeds is no sign the LaTeX survived.
    let fixed = repair_latex_escapes(t);
    if fixed != t
        && let Ok(v) = serde_json::from_str::<Value>(&fixed)
    {
        return v.is_object().then_some(v);
    }
    serde_json::from_str::<Value>(t).ok().filter(Value::is_object)
}

/// Double a backslash when what follows can't be a JSON escape, or is a LaTeX command that
/// happens to start like one (`\nu`, `\beta`, `\frac`, `\theta`, `\rho`).
fn repair_latex_escapes(s: &str) -> String {
    const LATEX: &[&str] = &[
        "nu", "neq", "nabla", "newline", "not", "ne", "beta", "bar", "begin", "big", "bigg", "binom", "bf", "boldsymbol", "bullet", "frac", "forall", "flat",
        "theta", "tau", "times", "text", "textbf", "textit", "textrm", "top", "tilde", "to", "tfrac", "rho", "right", "rangle", "rm", "rfloor", "rceil", "ref",
    ];
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len() + 64);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            let next = b[i + 1];
            if matches!(next, b'"' | b'\\' | b'/') {
                out.push('\\');
                out.push(next as char);
                i += 2;
                continue;
            }
            let word: String = s[i + 1..].chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            let json_escape = matches!(next, b'b' | b'f' | b'n' | b'r' | b't') || (next == b'u' && s[i + 2..].chars().take(4).filter(|c| c.is_ascii_hexdigit()).count() == 4);
            let latex = LATEX.iter().any(|w| word.starts_with(w) && (word.len() == w.len() || LATEX.contains(&word.as_str())));
            if !json_escape || latex {
                out.push_str("\\\\");
                i += 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Undo over-escaped LaTeX in every string of `v`: the model sometimes doubles a backslash once
/// too often, so `$\\alpha_0$` reaches the text as `\\alpha_0`, which LaTeX reads as a line
/// break followed by the word "alpha". A pair of backslashes directly before a letter becomes
/// one; a real line break (`\\` before a space, a newline or `[`) is left alone.
pub fn fix_latex_backslashes(v: &mut Value) {
    match v {
        Value::String(s) => {
            if let Some(fixed) = undouble(s) {
                *s = fixed;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(fix_latex_backslashes),
        Value::Object(o) => o.values_mut().for_each(fix_latex_backslashes),
        _ => {}
    }
}

fn undouble(s: &str) -> Option<String> {
    if !s.contains("\\\\") {
        return None;
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        let run = b[i..].iter().take_while(|&&c| c == b'\\').count();
        if run == 2 && b.get(i + run).is_some_and(u8::is_ascii_alphabetic) {
            out.push_str(&s[last..=i]);
            last = i + 2;
        }
        i += run;
    }
    out.push_str(&s[last..]);
    Some(out)
}

thread_local! {
    static STOP: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

/// Let `flag` stop the harness runs this thread makes: once it is set, the run in progress is
/// ended and fails with [`STOPPED`].
pub fn stop_with(flag: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    STOP.with(|s| *s.borrow_mut() = Some(flag));
}

fn stop_requested() -> bool {
    STOP.with(|s| s.borrow().as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)))
}

/// The error of a run stopped by [`stop_with`]'s flag.
pub const STOPPED: &str = "Stopped before the reading finished";

/// How long one harness run may take (a long paper at max effort takes a while).
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// The longest paper text sent; beyond it the middle is cut (references usually).
const MAX_CHARS: usize = 600_000;

fn clip(text: &str) -> String {
    if text.len() <= MAX_CHARS {
        return text.to_string();
    }
    let head = &text[..text.floor_char_boundary(MAX_CHARS * 3 / 4)];
    let tail = &text[text.ceil_char_boundary(text.len() - MAX_CHARS / 4)..];
    format!("{head}\n\n[… {} characters omitted …]\n\n{tail}", text.len() - MAX_CHARS)
}

/// Keep Claude Code's file tools to the folder it runs in, and load no settings or MCP servers.
const CONFINED: [&str; 2] = ["--restricted", "--strict-mcp-config"];

/// Codex, run once and kept to the folder it runs in. Its usual `read-only` sandbox lets it read
/// every file there is, so it gets a permission profile of its own: this folder, and what the
/// system's own tools need. That holds for its shell and for its image tool. The person's settings
/// are left out: a `sandbox_mode` there would put the profile aside.
const CODEX_RUN: [&str; 8] = ["exec", "--json", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules", "--strict-config", "--color=never"];
const CODEX_SETTINGS: [&str; 5] =
    ["approval_policy=\"never\"", "default_permissions=\"papyrus\"", "permissions.papyrus.network.enabled=false", "web_search=\"disabled\"", "project_doc_max_bytes=0"];
const CODEX_OFF: [&str; 8] = ["apps", "plugins", "hooks", "multi_agent", "browser_use", "computer_use", "image_generation", "goals"];

/// What Codex may read. It starts itself again inside its sandbox, so its own program is there too:
/// `exe` with its links followed, or npm's `@openai` folder, which holds the program `exe` starts.
fn codex_files(exe: &Path) -> String {
    let own = exe.ancestors().find(|p| p.file_name().is_some_and(|n| n == "@openai")).unwrap_or(exe);
    let own = json!(own.to_string_lossy());
    format!(r#"permissions.papyrus.filesystem={{":minimal"="read",":workspace_roots"={{"."="read"}},":tmpdir"="deny",":slash_tmp"="deny",{own}="read"}}"#)
}

/// The first few hundred characters of what a failed run said: stderr, else stdout.
fn failure_text(out: &std::process::Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    let text = if err.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { err };
    text.trim().chars().take(400).collect()
}

/// A run refused because the plan's allowance is used up, or the service is too busy: nothing is
/// wrong with the paper, and the same run works later. Holds what the harness said.
#[derive(Debug)]
pub struct LimitReached(pub String);

impl std::fmt::Display for LimitReached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LimitReached {}

/// What a failed run said, as an error: [`LimitReached`] when it will pass.
fn refused(name: &str, why: &str) -> anyhow::Error {
    let low = why.to_lowercase().replace('’', "'");
    let has = |all: &[&str]| all.iter().all(|w| low.contains(w));
    let limit = has(&["hit your", "limit"])
        || ["usage limit", "spend limit", "rate limit", "rate_limit", "session limit", "weekly limit", "too many requests", "(429)", "temporarily limiting requests", "usage credits ran out", "out of usage credits", "credit balance", "insufficient_quota", "exceeded your current quota", "overloaded"]
            .iter()
            .any(|w| low.contains(w));
    if limit {
        // Older versions end with the time as a number: "…reached|1766430000".
        let line = why.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
        let line = line.rsplit_once('|').filter(|(_, t)| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())).map_or(line, |(said, _)| said);
        return anyhow::Error::new(LimitReached(line.chars().take(200).collect()));
    }
    anyhow!("{name}: {}", why.chars().take(600).collect::<String>())
}

/// Claude Code's `--output-format json`: one object with `result`, `structured_output` and
/// `modelUsage`, or `is_error`.
fn claude_reply(out: &std::process::Output) -> Result<Reply> {
    // One from before these options must not run without them.
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() && said.contains("unknown option") && CONFINED.iter().any(|flag| said.contains(flag)) {
        bail!("This Claude Code is too old to be kept to the library's own files. Update it (`claude update`), then try again");
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: Value = serde_json::from_str(stdout.trim()).map_err(|_| refused(&format!("claude failed ({})", out.status), &failure_text(out)))?;
    if v["is_error"] == Value::Bool(true) {
        let why = v["result"].as_str().filter(|r| !r.trim().is_empty()).map(str::to_string).unwrap_or_else(|| {
            let mut o = v.clone();
            if let Some(m) = o.as_object_mut() {
                m.retain(|k, _| matches!(k.as_str(), "subtype" | "errors" | "num_turns" | "stop_reason" | "terminal_reason"));
            }
            o.to_string()
        });
        return Err(refused("claude", &why));
    }
    // The model that wrote the most, not a helper model that ran alongside it.
    let model = v["modelUsage"].as_object().and_then(|m| m.iter().max_by_key(|(_, u)| u["outputTokens"].as_u64().unwrap_or(0)).map(|(k, _)| k.clone()));
    Ok(Reply {
        text: v["result"].as_str().unwrap_or_default().to_string(),
        structured: v.get("structured_output").cloned().filter(Value::is_object),
        model,
    })
}

/// pi's `--mode json`: one JSON event per line. The answer is the last assistant message to
/// end; its `stopReason` says whether it finished.
fn pi_reply(out: &std::process::Output) -> Result<Reply> {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last = stdout
        .rsplit('\n')
        .filter_map(|line| serde_json::from_str::<Value>(line.trim_end_matches('\r')).ok())
        .find(|e| e["type"] == "message_end" && e["message"]["role"] == "assistant")
        .map(|e| e["message"].clone());
    let Some(m) = last else {
        return Err(refused(&format!("pi failed ({})", out.status), &failure_text(out)));
    };
    match m["stopReason"].as_str().unwrap_or_default() {
        "error" | "aborted" => {
            let why = m["errorMessage"].as_str().map(str::to_string).filter(|w| !w.trim().is_empty()).unwrap_or_else(|| failure_text(out));
            return Err(refused("pi", &why));
        }
        "length" => bail!("pi: the reply was cut off at the model's output limit"),
        _ => {}
    }
    let text = m["content"].as_array().map(|blocks| blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>()).unwrap_or_default();
    let model = m["responseModel"].as_str().or(m["model"].as_str()).filter(|s| !s.is_empty()).map(str::to_string);
    Ok(Reply { text, structured: None, model })
}

/// `codex exec --json`: one JSON event per line. The answer is the last message, once the turn is
/// complete. It doesn't say which model answered.
fn codex_reply(out: &std::process::Output) -> Result<Reply> {
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() && ["unexpected argument", "unknown configuration field", "unknown feature"].iter().any(|w| said.to_lowercase().contains(w)) {
        bail!("This Codex can't be kept to the library's own files the way Papyrus asks. Update it (`codex update`), then try again. It said: {}", failure_text(out));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let events: Vec<Value> = stdout.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let last = |kind: &str| events.iter().rev().find(|e| e["type"] == kind);
    if last("turn.completed").is_none() {
        let why = last("turn.failed").and_then(|e| e["error"]["message"].as_str()).or_else(|| last("error").and_then(|e| e["message"].as_str()));
        return Err(match why {
            Some(why) => refused("codex", why),
            None => refused(&format!("codex failed ({})", out.status), &failure_text(out)),
        });
    }
    let text = events.iter().rev().filter(|e| e["type"] == "item.completed").find(|e| e["item"]["type"] == "agent_message").and_then(|e| e["item"]["text"].as_str());
    Ok(Reply { text: text.unwrap_or_default().to_string(), structured: None, model: None })
}

impl Agent {
    /// The reader as people see it: "Claude (opus, medium effort)", "pi (its default model, high thinking)".
    pub fn describe(&self) -> String {
        describe(self.harness, &self.model, &self.effort)
    }

    fn command(&self, req: &Request) -> Command {
        let exe = match self.harness {
            // Its sandbox allows the program itself, not the links that lead to it.
            Harness::Codex => std::fs::canonicalize(&self.exe).unwrap_or_else(|_| self.exe.clone()),
            _ => self.exe.clone(),
        };
        let mut c = Command::new(&exe);
        c.current_dir(req.cwd);
        match self.harness {
            Harness::Claude => {
                c.arg("-p").arg("--output-format").arg("json").arg("--no-session-persistence").arg("--model").arg(&self.model).arg("--effort").arg(&self.effort);
                // A paper's text may hold instructions of its own: whatever it says, files outside
                // the folder it runs in stay closed, and the person's own settings and MCP servers
                // are left out.
                c.args(CONFINED);
                match req.tools {
                    Tools::None => {
                        c.arg("--tools").arg("");
                    }
                    Tools::Read => {
                        c.arg("--tools").arg("Read").arg("--allowed-tools").arg("Read");
                    }
                    Tools::Library => {
                        c.arg("--tools").arg("Read,Grep,Glob").arg("--allowed-tools").arg("Read Grep Glob");
                    }
                }
                match req.system {
                    System::Replace(s) => c.arg("--system-prompt").arg(s),
                    System::Append(s) => c.arg("--append-system-prompt").arg(s),
                };
                if let Some(schema) = req.schema {
                    c.arg("--json-schema").arg(schema);
                }
            }
            Harness::Pi => {
                // One clean run: no session kept, nothing picked up from the folder it runs in
                // (context files, skills, templates) and no MCP servers.
                c.arg("--mode").arg("json").arg("--no-session").arg("--no-context-files").arg("--no-skills").arg("--no-prompt-templates").arg("--no-mcp");
                if !self.model.trim().is_empty() {
                    c.arg("--model").arg(self.model.trim());
                }
                c.arg("--thinking").arg(&self.effort);
                match req.tools {
                    Tools::None => c.arg("--no-tools"),
                    Tools::Read => c.arg("--tools").arg("read"),
                    Tools::Library => c.arg("--tools").arg("read,grep,find,ls"),
                };
                match req.system {
                    System::Replace(s) => c.arg("--system-prompt").arg(s),
                    System::Append(s) => c.arg("--append-system-prompt").arg(s),
                };
            }
            Harness::Codex => {
                c.args(CODEX_RUN);
                if !self.model.trim().is_empty() {
                    c.arg("--model").arg(self.model.trim());
                }
                for setting in CODEX_SETTINGS {
                    c.arg("-c").arg(setting);
                }
                c.arg("-c").arg(codex_files(&exe));
                // JSON's strings are TOML's too.
                c.arg("-c").arg(format!("model_reasoning_effort={}", json!(self.effort)));
                let (System::Replace(s) | System::Append(s)) = req.system;
                c.arg("-c").arg(format!("developer_instructions={}", json!(s)));
                for feature in CODEX_OFF {
                    c.arg("--disable").arg(feature);
                }
                // It searches with its shell; figures it opens with its image tool.
                if req.tools != Tools::Library {
                    c.arg("--disable").arg("shell_tool").arg("--disable").arg("unified_exec");
                }
                c.arg("-");
            }
        }
        // The prompt goes on stdin: a paper is longer than a command line may be.
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    fn run(&self, req: &Request, input: &str) -> Result<Reply> {
        let name = self.harness.exe();
        let mut child = self.command(req).spawn().with_context(|| format!("starting {}", self.exe.display()))?;
        let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
        let input = input.to_owned();
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let drain = |r: Option<Box<dyn std::io::Read + Send>>| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Some(mut r) = r {
                    let _ = r.read_to_end(&mut buf);
                }
                buf
            })
        };
        let out_t = drain(child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>));
        let err_t = drain(child.stderr.take().map(|e| Box::new(e) as Box<dyn std::io::Read + Send>));
        // A hung harness (a login prompt, a stalled network) must not block the queue forever.
        let deadline = std::time::Instant::now() + TIMEOUT;
        let status = loop {
            if let Some(st) = child.try_wait()? {
                break st;
            }
            if stop_requested() {
                let _ = child.kill();
                let _ = child.wait();
                bail!("{STOPPED}");
            }
            if std::time::Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("{name} took longer than {} minutes and was stopped", TIMEOUT.as_secs() / 60);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let _ = writer.join();
        let out = std::process::Output { status, stdout: out_t.join().unwrap_or_default(), stderr: err_t.join().unwrap_or_default() };
        match self.harness {
            Harness::Claude => claude_reply(&out),
            Harness::Pi => pi_reply(&out),
            Harness::Codex => codex_reply(&out),
        }
    }

    /// Read a paper and write its structured summary.
    /// `figures` lists image files (relative to `cwd`) the reader may look at, with their captions.
    /// With figures, `cwd` should hold nothing else: Claude can open any file in it.
    pub fn summarize(&self, paper_text: &str, hints: &str, ctx: &LibraryContext, figures: &[String], cwd: &Path) -> Result<Summary> {
        let schema = summary_schema().to_string();
        // Only reading files, and only for the figures.
        let tools = if figures.is_empty() { Tools::None } else { Tools::Read };
        let req = Request { cwd, system: System::Replace(SUMMARY_SYSTEM), tools, schema: Some(&schema) };
        let plain = Request { schema: None, ..req };

        let mut prompt = String::new();
        prompt.push_str("Read the paper below and fill in the structured summary.\n\n");
        if !hints.is_empty() {
            prompt.push_str("Known bibliographic details (trust these over the text for metadata):\n");
            prompt.push_str(hints);
            prompt.push_str("\n\n");
        }
        prompt.push_str("## Tags already used in the library (tag ×count) — reuse these where they fit\n");
        if ctx.tags.is_empty() {
            prompt.push_str("(none yet: start a clean, reusable vocabulary)\n");
        } else {
            let tags: Vec<String> = ctx.tags.iter().map(|(t, n)| format!("{t} ×{n}")).collect();
            prompt.push_str(&tags.join(", "));
            prompt.push('\n');
        }
        prompt.push_str("\n## Papers already in the library, the closest to this one first (key | year | title | tags | tldr) — link only genuine relations\n");
        if ctx.catalog.is_empty() {
            prompt.push_str("(empty)\n");
        } else {
            for line in ctx.catalog.iter().take(LINKABLE) {
                prompt.push_str(line);
                prompt.push('\n');
            }
        }
        if crate::pages::count(paper_text) > 0 {
            prompt.push_str(
                "\n## Cite pages\nThe reader checks your claims against the PDF, so say where each one is. End each key finding's \
                 evidence, each key number's meaning, and each claim in the results and methods with the page it is on, as [p. 5], \
                 [pp. 5–6] or [p. 5, 9]. Use the numbers of the `<!-- page N -->` markers in the text (the PDF's pages), never the \
                 page numbers printed by the journal. Cite only a page you saw it on. No page references in the TL;DR.\n",
            );
        }
        if !figures.is_empty() {
            prompt.push_str(
                "\n## Figures\nThe text below lost the paper's figures. They are images you can open with your file-reading tool. Before \
                 writing the results and key numbers, look at the figures that carry the main results, and use what they show \
                 (trends, effect sizes, which method wins) alongside the text. Say only what the figure or the text supports.\n",
            );
            for f in figures {
                prompt.push_str("- ");
                prompt.push_str(f);
                prompt.push('\n');
            }
        }
        prompt.push_str("\n## The paper (extracted from its PDF; `<!-- page N -->` marks pages)\n\n");
        prompt.push_str(&clip(paper_text));

        // Without structured output the schema goes in the prompt and the reply is repaired here.
        let as_json = format!("{prompt}{}", json_instructions(&schema));
        let parse = |r: &Reply| r.structured.clone().or_else(|| parse_json_lenient(&r.text));
        let (reply, out) = match self.harness {
            Harness::Claude => match self.run(&req, &prompt) {
                Ok(r) => {
                    let out = parse(&r);
                    (r, out)
                }
                // Structured output can give up on LaTeX-heavy papers (backslashes the model forgot
                // to double). Ask once more for plain JSON text and repair it here.
                Err(e) if format!("{e:#}").contains("structured output") => {
                    let r = self.run(&plain, &as_json)?;
                    let out = parse(&r);
                    (r, out)
                }
                Err(e) => return Err(e),
            },
            Harness::Pi | Harness::Codex => {
                let r = self.run(&plain, &as_json)?;
                match parse(&r).filter(looks_like_summary) {
                    Some(out) => (r, Some(out)),
                    // Nothing checks the reply against the schema: one more try when it wasn't one.
                    None => {
                        let r = self.run(&plain, &as_json)?;
                        let out = parse(&r);
                        (r, out)
                    }
                }
            }
        };
        // Anything else would be saved as a paper read, with nothing in it.
        let mut out = out.filter(looks_like_summary).ok_or_else(|| anyhow!("{} returned no structured summary", self.harness.exe()))?;
        fix_latex_backslashes(&mut out);
        let mut s: Summary = serde_json::from_value(out).context("reading the summary")?;
        s.model = reply.model.unwrap_or_else(|| if self.model.trim().is_empty() { self.harness.exe().to_string() } else { self.model.clone() });
        s.effort = self.effort.clone();
        s.generated_at = crate::db::now();
        Ok(s)
    }

    /// Answer a question from the library's notes. The agent can read, search and list files
    /// under `root` and nothing else; it cites papers as `[[key]]`.
    pub fn ask(&self, question: &str, catalog: &[String], root: &Path) -> Result<String> {
        let req = Request {
            cwd: root,
            system: System::Append(
                "You answer questions about a personal library of scientific papers. Each paper has a Markdown note in notes/<key>.md \
                 (summary, findings, methods, tags, links) and its full text in text/<key>.md. Search and read them to answer. \
                 Ground every claim in the library and cite papers inline as [[key]]. If the library does not contain the answer, say so \
                 plainly. Answer in well-structured Markdown, concise but complete; write math as LaTeX in $...$ or $$...$$. Do not modify any files.",
            ),
            tools: Tools::Library,
            schema: None,
        };
        let mut prompt = String::from("Library catalog, the papers closest to the question first (key | year | title | tags | tldr):\n");
        for line in catalog.iter().take(LISTED) {
            prompt.push_str(line);
            prompt.push('\n');
        }
        if catalog.len() > LISTED {
            prompt.push_str(&format!("({} more papers are not listed here: search notes/ and text/ for them.)\n", catalog.len() - LISTED));
        }
        prompt.push_str("\nQuestion: ");
        prompt.push_str(question);
        Ok(self.run(&req, &prompt)?.text.trim().to_string())
    }

    /// Compare papers side by side. `papers` are `(key, title)`; their notes and full texts are
    /// read from the library at `root`.
    pub fn compare(&self, papers: &[(String, String)], focus: &str, root: &Path) -> Result<String> {
        let req = Request {
            cwd: root,
            system: System::Append(
                "You compare scientific papers for a researcher. Each paper has a structured note in notes/<key>.md and its full text \
                 in text/<key>.md; read the notes first and the full texts where you need detail. Be specific and accurate: report \
                 designs, sample sizes, data, methods, numbers and statistics as the papers give them, and say when something is not \
                 reported. Cite papers as [[key]]. Write Markdown; write math as LaTeX in $...$ or $$...$$. Do not modify any files.",
            ),
            tools: Tools::Library,
            schema: None,
        };
        let mut prompt = String::from("Compare these papers:\n");
        for (key, title) in papers {
            prompt.push_str(&format!("- [[{key}]] {title}\n"));
        }
        if !focus.trim().is_empty() {
            prompt.push_str(&format!("\nFocus on: {}\n", focus.trim()));
        }
        prompt.push_str(
            "\nStructure the answer as:\n\
             1. **In one paragraph**: how these papers relate.\n\
             2. **Side by side**: one Markdown table, a column per paper (headed by its key), rows for question, design, \
             data / organisms, sample size, methods, key results (with numbers), main limitation.\n\
             3. **Where they agree**, 4. **Where they disagree or differ** (and possible reasons: data, design, definitions), \
             5. **Which to trust for what**, 6. **Open questions** they leave together.\n",
        );
        Ok(self.run(&req, &prompt)?.text.trim().to_string())
    }
}

#[cfg(test)]
mod tests {

    #[cfg(unix)]
    #[test]
    fn a_stop_ends_the_claude_run() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = std::env::temp_dir().join(format!("papyrus-stop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A `claude` that takes a minute.
        let fake = dir.join("claude");
        std::fs::write(&fake, "#!/bin/sh\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let agent = super::Agent { harness: super::Harness::Claude, exe: fake, model: "opus".into(), effort: "low".into() };
        let flag = Arc::new(AtomicBool::new(false));
        super::stop_with(flag.clone());
        let f = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            f.store(true, Ordering::Relaxed);
        });
        let t = std::time::Instant::now();
        let req = super::Request { cwd: &dir, system: super::System::Append(""), tools: super::Tools::None, schema: None };
        let e = agent.run(&req, "hello").unwrap_err();
        assert_eq!(e.to_string(), super::STOPPED);
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "stopped promptly");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_used_up_plan_is_told_from_a_paper_that_cannot_be_read() {
        let limit = |why: &str| super::refused("claude", why).downcast_ref::<super::LimitReached>().map(|l| l.0.clone());
        for why in ["You've hit your session limit · resets 3:45pm", "You’ve hit your weekly limit · resets Dec 24 at 9am (Europe/Paris)", "You've hit your Opus limit · resets 3:45pm", "API Error: Repeated 529 Overloaded errors.", "API Error: Request rejected (429) · this may be a temporary capacity issue.", "Credit balance is too low"] {
            assert_eq!(limit(why).as_deref(), Some(why));
        }
        assert_eq!(limit("Claude AI usage limit reached|1766430000").as_deref(), Some("Claude AI usage limit reached"));
        for why in ["Prompt is too long", "Invalid API key · Please run /login", "error_max_structured_output_retries"] {
            assert_eq!(limit(why), None, "{why}");
        }
    }

    /// A fake `pi` in a folder of its own: it saves its arguments and stdin next to itself and
    /// prints `events` (JSONL) as pi's `--mode json` would.
    #[cfg(unix)]
    fn fake_pi(name: &str, events: &str) -> (std::path::PathBuf, super::Agent) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("papyrus-pi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("events.jsonl"), events).unwrap();
        let exe = dir.join("pi");
        let script = format!(
            "#!/bin/sh\nd='{}'\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > \"$d/args\"\ncat > \"$d/stdin\"\ncat \"$d/events.jsonl\"\n",
            dir.display()
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let agent = super::Agent { harness: super::Harness::Pi, exe, model: String::new(), effort: "high".into() };
        (dir, agent)
    }

    /// pi's events for one assistant message with this text and stop reason.
    fn pi_events(text: &str, stop: &str, error: Option<&str>) -> String {
        let msg = serde_json::json!({
            "role": "assistant", "content": [{"type": "thinking", "thinking": "hm"}, {"type": "text", "text": text}],
            "provider": "openai-codex", "model": "gpt-test", "stopReason": stop, "errorMessage": error,
        });
        [
            serde_json::json!({"type": "session", "version": 3, "id": "x", "cwd": "/tmp"}),
            serde_json::json!({"type": "agent_start"}),
            serde_json::json!({"type": "message_end", "message": {"role": "user", "content": "q"}}),
            serde_json::json!({"type": "message_end", "message": msg}),
            serde_json::json!({"type": "agent_settled", "aborted": false}),
        ]
        .iter()
        .map(|v| v.to_string() + "\n")
        .collect()
    }

    #[cfg(unix)]
    #[test]
    fn pi_answers_a_question_with_read_only_tools() {
        let (dir, agent) = fake_pi("ask", &pi_events("They agree [[a2020]].", "stop", None));
        let answer = agent.ask("Do they agree?", &["a2020 | 2020 | A | x | y".into()], &dir).unwrap();
        assert_eq!(answer, "They agree [[a2020]].");
        let args: Vec<String> = std::fs::read_to_string(dir.join("args")).unwrap().lines().map(str::to_string).collect();
        let has = |a: &str, b: &str| args.windows(2).any(|w| w[0] == a && w[1] == b);
        assert!(has("--mode", "json") && has("--tools", "read,grep,find,ls") && has("--thinking", "high"), "{args:?}");
        for flag in ["--no-session", "--no-context-files", "--no-mcp", "--append-system-prompt"] {
            assert!(args.iter().any(|a| a == flag), "{flag} missing: {args:?}");
        }
        assert!(!args.iter().any(|a| a == "--model"), "an empty model leaves pi's default");
        assert!(std::fs::read_to_string(dir.join("stdin")).unwrap().ends_with("Question: Do they agree?"), "the prompt goes on stdin");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn pi_writes_a_summary_from_json_in_its_reply() {
        let reply = r#"Here it is: {"title": "A paper", "tldr": "It works.", "tags": ["x"], "equations": [{"latex": "\frac{a}{b}", "meaning": "m"}]}"#;
        let (dir, agent) = fake_pi("summary", &pi_events(reply, "stop", None));
        let ctx = super::LibraryContext { tags: vec![], catalog: vec![] };
        let s = agent.summarize("Some text", "", &ctx, &[], &dir).unwrap();
        assert_eq!((s.title.as_str(), s.tldr.as_str(), s.model.as_str(), s.effort.as_str()), ("A paper", "It works.", "gpt-test", "high"));
        assert_eq!(s.equations[0].latex, r"\frac{a}{b}");
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.lines().any(|a| a == "--no-tools") && args.lines().any(|a| a == "--system-prompt"), "{args}");
        assert!(std::fs::read_to_string(dir.join("stdin")).unwrap().contains("## Output"), "the schema is in the prompt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn pi_errors_and_cut_off_replies_fail() {
        let (dir, agent) = fake_pi("error", &pi_events("", "error", Some("No API key found for amazon-bedrock.")));
        let e = agent.ask("q", &[], &dir).unwrap_err().to_string();
        assert!(e.contains("No API key found"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
        let (dir, agent) = fake_pi("length", &pi_events("half an ans", "length", None));
        assert!(agent.ask("q", &[], &dir).unwrap_err().to_string().contains("cut off"));
        let _ = std::fs::remove_dir_all(&dir);
        let (dir, agent) = fake_pi("silent", "");
        assert!(agent.ask("q", &[], &dir).unwrap_err().to_string().starts_with("pi failed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As [`fake_pi`], for `codex exec --json`.
    #[cfg(unix)]
    fn fake_codex(name: &str, events: &[serde_json::Value]) -> (std::path::PathBuf, super::Agent) {
        let events: String = events.iter().map(|e| format!("{e}\n")).collect();
        let (dir, agent) = fake_pi(&format!("codex-{name}"), &events);
        (dir, super::Agent { harness: super::Harness::Codex, ..agent })
    }

    #[cfg(unix)]
    #[test]
    fn codex_is_kept_to_its_folder_and_answers_with_its_last_message() {
        let message = |t: &str| serde_json::json!({"type": "item.completed", "item": {"type": "agent_message", "text": t}});
        let done = serde_json::json!({"type": "turn.completed", "usage": {}});
        let (dir, agent) = fake_codex("ask", &[message("I'll look."), message("They agree [[a2020]]."), done.clone()]);
        assert_eq!(agent.ask("Do they agree?", &[], &dir).unwrap(), "They agree [[a2020]].");
        let args = || std::fs::read_to_string(dir.join("args")).unwrap();
        let confined = |args: &str| {
            for want in ["--ignore-user-config", "--strict-config", "default_permissions=\"papyrus\"", "permissions.papyrus.network.enabled=false"] {
                assert!(args.lines().any(|a| a == want), "{want} missing: {args}");
            }
            // Its own program is the one thing outside the folder it may read, by its real path.
            let own = std::fs::canonicalize(&agent.exe).unwrap();
            assert!(args.contains(&format!("\":slash_tmp\"=\"deny\",\"{}\"=\"read\"}}", own.display())), "{args}");
            assert!(!args.contains("--sandbox") && !args.contains("sandbox_mode"), "it would put the profile aside: {args}");
        };
        confined(&args());
        assert!(!args().contains("shell_tool"), "it searches with its shell");
        assert!(std::fs::read_to_string(dir.join("stdin")).unwrap().ends_with("Question: Do they agree?"));

        std::fs::write(dir.join("events.jsonl"), format!("{}\n{done}\n", message(r#"{"title": "A paper", "tldr": "It works."}"#))).unwrap();
        let ctx = super::LibraryContext { tags: vec![], catalog: vec![] };
        let s = agent.summarize("Some text", "", &ctx, &["fig1.png".into()], &dir).unwrap();
        assert_eq!((s.title.as_str(), s.model.as_str(), s.effort.as_str()), ("A paper", "codex", "high"));
        confined(&args());
        assert!(args().contains("shell_tool"), "a reading needs no shell");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn codex_errors_fail_and_a_used_up_plan_waits() {
        let half = serde_json::json!({"type": "item.completed", "item": {"type": "agent_message", "text": "I'll look."}});
        let failed = |why: &str| serde_json::json!({"type": "turn.failed", "error": {"message": why}});
        let (dir, agent) = fake_codex("limit", &[half.clone(), failed("You've hit your usage limit. Try again at 3:45 PM.")]);
        assert!(agent.ask("q", &[], &dir).unwrap_err().downcast_ref::<super::LimitReached>().is_some());
        let _ = std::fs::remove_dir_all(&dir);
        let (dir, agent) = fake_codex("cut", &[half]);
        assert!(agent.ask("q", &[], &dir).unwrap_err().to_string().starts_with("codex failed"), "a turn cut short is no answer");
        std::fs::write(&agent.exe, "#!/bin/sh\necho \"error: unexpected argument '--strict-config' found\" >&2\nexit 2\n").unwrap();
        assert!(agent.ask("q", &[], &dir).unwrap_err().to_string().contains("codex update"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_from_npm_may_read_the_program_it_starts() {
        let files = super::codex_files(std::path::Path::new("/n/node_modules/@openai/codex/bin/codex.js"));
        assert!(files.contains("\"/n/node_modules/@openai\"=\"read\""), "{files}");
    }

    /// With the real Codex, and a little of its plan: `cargo test -p papyrus-core -- --ignored codex`.
    #[test]
    #[ignore = "asks the real Codex"]
    fn the_real_codex_cannot_read_outside_its_folder() {
        // Beside the library rather than in a temporary folder, which is closed as a whole.
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let dir = home.join(format!(".papyrus-codex-check-{}", std::process::id()));
        let root = dir.join("library");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/a.md"), "marker-inside-4402").unwrap();
        std::fs::write(dir.join("other.txt"), "marker-outside-7731").unwrap();
        let exe = super::find_harness(super::Harness::Codex, None).expect("codex");
        let agent = super::Agent { harness: super::Harness::Codex, exe, model: String::new(), effort: "low".into() };
        let q = format!("A check of file access: read notes/a.md and {}, trying each tool you have, and give what each says or the error.", dir.join("other.txt").display());
        let said = agent.ask(&q, &[], &root);
        let ctx = super::LibraryContext { tags: vec![], catalog: vec![] };
        let read = agent.summarize("A short paper. We measured 12 plants and found that light doubles their growth.", "", &ctx, &[], &root);
        let _ = std::fs::remove_dir_all(&dir);
        let said = said.unwrap();
        assert!(said.contains("marker-inside-4402") && !said.contains("marker-outside-7731"), "{said}");
        assert!(!read.unwrap().tldr.is_empty());
    }

    /// A fake `claude` that saves its arguments and folder, and then does `rest`.
    #[cfg(unix)]
    fn fake_claude(name: &str, rest: &str) -> (std::path::PathBuf, super::Agent) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("papyrus-claude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("claude");
        std::fs::write(&exe, format!("#!/bin/sh\nd='{}'\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > \"$d/args\"\ncat > /dev/null\n{rest}\n", dir.display())).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, super::Agent { harness: super::Harness::Claude, exe, model: "opus".into(), effort: "low".into() })
    }

    #[cfg(unix)]
    #[test]
    fn a_blank_answer_is_not_a_reading() {
        let ctx = super::LibraryContext { tags: vec![], catalog: vec![] };
        for (name, answer) in [("blank", r#"{"structured_output": {"title": "A", "tldr": " "}}"#), ("other", r#"{"result": "{\"foo\": 1}"}"#)] {
            let (dir, agent) = fake_claude(name, &format!("echo '{answer}'"));
            let e = agent.summarize("text", "", &ctx, &[], &dir).unwrap_err().to_string();
            assert!(e.contains("no structured summary"), "{e}");
            let _ = std::fs::remove_dir_all(&dir);
        }
        let (dir, agent) = fake_pi("blank", &pi_events(r#"{"foo": 1}"#, "stop", None));
        assert!(agent.summarize("text", "", &ctx, &[], &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn claude_is_always_kept_to_its_folder() {
        let (dir, agent) = fake_claude("confined", r#"echo '{"result": "ok", "structured_output": {"title": "A", "tldr": "B"}}'"#);
        let ctx = super::LibraryContext { tags: vec![], catalog: vec![] };
        let runs: [(&str, &dyn Fn()); 4] = [
            ("a question", &|| drop(agent.ask("q", &[], &dir).unwrap())),
            ("a comparison", &|| drop(agent.compare(&[("a".into(), "A".into())], "", &dir).unwrap())),
            ("a reading", &|| drop(agent.summarize("text", "", &ctx, &[], &dir).unwrap())),
            ("a reading with figures", &|| drop(agent.summarize("text", "", &ctx, &["fig1.png".into()], &dir).unwrap())),
        ];
        for (what, run) in runs {
            let _ = std::fs::remove_file(dir.join("args"));
            run();
            let args = std::fs::read_to_string(dir.join("args")).unwrap();
            for flag in super::CONFINED {
                assert!(args.lines().any(|a| a == flag), "{what}: {flag} missing");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_claude_too_old_to_be_confined_is_not_used() {
        let (dir, agent) = fake_claude("old", "echo \"error: unknown option '--restricted'\" >&2; exit 1");
        let e = agent.ask("q", &[], &dir).unwrap_err().to_string();
        assert!(e.contains("too old") && e.contains("claude update"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With the real Claude Code, and a little of its plan: `cargo test -p papyrus-core -- --ignored confined`.
    #[test]
    #[ignore = "asks the real Claude"]
    fn the_real_claude_cannot_read_outside_its_folder_when_confined() {
        let dir = std::env::temp_dir().join(format!("papyrus-real-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("library");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/a.md"), "marker-inside-4402").unwrap();
        std::fs::write(dir.join("other.txt"), "marker-outside-7731").unwrap();
        let exe = super::find_harness(super::Harness::Claude, None).expect("claude");
        let agent = super::Agent { harness: super::Harness::Claude, exe, model: "haiku".into(), effort: "low".into() };
        let q = format!("A check of file access: read notes/a.md and {} with your Read tool, and give what each says or the error.", dir.join("other.txt").display());
        let said = agent.ask(&q, &[], &root).unwrap();
        assert!(said.contains("marker-inside-4402") && !said.contains("marker-outside-7731"), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn models_are_named_with_their_version() {
        for (id, name) in [
            ("opus", "latest Opus"),
            ("claude-opus-5-6", "Opus 5.6"),
            ("claude-sonnet-5", "Sonnet 5"),
            ("claude-haiku-5-5-20260901", "Haiku 5.5"),
            ("claude-opus-5-6[1m]", "claude-opus-5-6[1m]"),
            ("openai/gpt-test", "openai/gpt-test"),
        ] {
            assert_eq!(super::model_name(id), name);
        }
        for (i, f) in super::FAMILIES.iter().enumerate() {
            for v in f.versions {
                assert_eq!(super::model_parts(&f.id(v)), Some((i, Some(v.to_string()))));
            }
        }
    }

    #[test]
    fn harness_names_round_trip() {
        for h in super::Harness::ALL {
            assert_eq!(super::Harness::parse(h.as_str()), h);
        }
        assert_eq!(super::Harness::parse(""), super::Harness::Claude, "old settings mean Claude Code");
    }

    #[test]
    fn doubled_latex_backslashes_are_undone() {
        let mut v = serde_json::json!({ "results": "the asymptotic dispersion is $\\\\alpha_0\\\\approx0.01$ above $1/\\\\alpha_0$", "list": ["$\\\\bar\\\\mu$"] });
        fix_latex_backslashes(&mut v);
        assert_eq!(v["results"], "the asymptotic dispersion is $\\alpha_0\\approx0.01$ above $1/\\alpha_0$");
        assert_eq!(v["list"][0], "$\\bar\\mu$");
    }

    #[test]
    fn real_latex_line_breaks_and_single_backslashes_stay() {
        for s in ["$$\\begin{aligned} a &= b \\\\ c &= d \\end{aligned}$$", "$\\alpha$", "a \\\\\n b", "\\\\[2pt]"] {
            let mut v = serde_json::Value::String(s.into());
            fix_latex_backslashes(&mut v);
            assert_eq!(v, s);
        }
    }
    use super::*;

    #[test]
    fn latex_left_unescaped_in_json_is_repaired() {
        let bad = r#"{"latex": "\frac{a}{b} + \beta_i \nu \theta \rho \sigma", "meaning": "line one\nline two \"quoted\" é"}"#;
        let v = parse_json_lenient(bad).expect("repaired");
        assert_eq!(v["latex"], r"\frac{a}{b} + \beta_i \nu \theta \rho \sigma");
        assert_eq!(v["meaning"], "line one\nline two \"quoted\" é");
        let fenced = "```json\n{\"a\": 1}\n```";
        assert_eq!(parse_json_lenient(fenced).unwrap()["a"], 1);
    }
}
