//! The reading agent: Claude Code run headless (`claude -p`), with the person's own login.
//! Summaries come back as JSON matching [`summary_schema`]; questions about the library are
//! answered by an agent that may read (only read) the library's notes.

use crate::model::Summary;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Find the `claude` executable: the configured path, then `PATH`, then usual install places.
pub fn find_claude(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = configured.filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [".local/bin/claude", ".claude/local/claude", ".npm-global/bin/claude", ".bun/bin/claude"].iter().map(|p| home.join(p)).find(|p| p.is_file())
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
                    "evidence": s("What supports it: experiment, figure/table, statistic")
                }, "required": ["finding", "evidence"] }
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
                    "data_code_availability": s("Where data and code are available, or 'not stated'")
                },
                "required": ["overview", "study_design", "techniques", "datasets", "organisms_or_systems", "sample_size", "statistics", "software", "data_code_availability"]
            },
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
        "required": ["title", "authors", "year", "venue", "doi", "paper_type", "field", "tldr", "research_question", "summary", "key_findings", "methods", "results", "key_numbers", "equations", "conclusions", "strengths", "limitations", "future_directions", "significance", "glossary", "tags", "related"]
    })
}

const SUMMARY_SYSTEM: &str = "You are a meticulous senior scientist who reads papers for a research group and writes \
structured digests of them. Be accurate and specific: report numbers, effect sizes, sample sizes and statistics as \
written; never invent results, datasets or citations. When the text is ambiguous or a detail is missing, say so. \
Judge the work critically but fairly. Write for a scientist who is smart but outside the subfield. \
Write mathematics as LaTeX: inline as $...$ and display equations as $$...$$ on their own lines; never put a bare $ \
before a number (write USD 5, not a dollar sign).";

/// Everything the agent sees besides the paper.
pub struct LibraryContext {
    /// `(tag, count)` pairs already in use.
    pub tags: Vec<(String, usize)>,
    /// One line per paper already in the library: `key | year | title | tags | tldr`.
    pub catalog: Vec<String>,
}

pub struct Agent {
    pub claude: PathBuf,
    pub model: String,
    /// Thinking effort: low, medium, high, xhigh, max.
    pub effort: String,
}

/// How long one `claude` run may take (a long paper at max effort takes a while).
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

impl Agent {
    fn command(&self, cwd: &Path) -> Command {
        let mut c = Command::new(&self.claude);
        c.current_dir(cwd).arg("-p").arg("--output-format").arg("json").arg("--no-session-persistence").arg("--model").arg(&self.model).arg("--effort").arg(&self.effort);
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    fn run(&self, mut cmd: Command, input: &str) -> Result<Value> {
        let mut child = cmd.spawn().with_context(|| format!("starting {}", self.claude.display()))?;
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
        // A hung `claude` (a login prompt, a stalled network) must not block the queue forever.
        let deadline = std::time::Instant::now() + TIMEOUT;
        let status = loop {
            if let Some(st) = child.try_wait()? {
                break st;
            }
            if std::time::Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("claude took longer than {} minutes and was stopped", TIMEOUT.as_secs() / 60);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let _ = writer.join();
        let out = std::process::Output { status, stdout: out_t.join().unwrap_or_default(), stderr: err_t.join().unwrap_or_default() };
        let stdout = String::from_utf8_lossy(&out.stdout);
        let v: Value = serde_json::from_str(stdout.trim()).map_err(|_| {
            let err = String::from_utf8_lossy(&out.stderr);
            let msg = if err.trim().is_empty() { stdout.chars().take(400).collect::<String>() } else { err.chars().take(400).collect() };
            anyhow!("claude failed ({}): {}", out.status, msg.trim())
        })?;
        if v["is_error"] == Value::Bool(true) {
            let why = v["result"].as_str().filter(|r| !r.trim().is_empty()).map(str::to_string).unwrap_or_else(|| {
                let mut o = v.clone();
                if let Some(m) = o.as_object_mut() {
                    m.retain(|k, _| matches!(k.as_str(), "subtype" | "errors" | "num_turns" | "stop_reason" | "terminal_reason"));
                }
                o.to_string()
            });
            bail!("claude: {}", why.chars().take(600).collect::<String>());
        }
        Ok(v)
    }

    /// Read a paper and write its structured summary.
    pub fn summarize(&self, paper_text: &str, hints: &str, ctx: &LibraryContext, cwd: &Path) -> Result<Summary> {
        let schema = summary_schema().to_string();
        let mut cmd = self.command(cwd);
        cmd.arg("--tools").arg("").arg("--system-prompt").arg(SUMMARY_SYSTEM).arg("--json-schema").arg(&schema);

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
        prompt.push_str("\n## Papers already in the library (key | year | title | tags | tldr) — link only genuine relations\n");
        if ctx.catalog.is_empty() {
            prompt.push_str("(empty)\n");
        } else {
            for line in ctx.catalog.iter().take(400) {
                prompt.push_str(line);
                prompt.push('\n');
            }
        }
        prompt.push_str("\n## The paper (extracted from its PDF; `<!-- page N -->` marks pages)\n\n");
        prompt.push_str(&clip(paper_text));

        let v = self.run(cmd, &prompt)?;
        let out = v.get("structured_output").cloned().filter(|o| o.is_object()).or_else(|| v["result"].as_str().and_then(|r| serde_json::from_str(r).ok()));
        let out = out.ok_or_else(|| anyhow!("claude returned no structured summary"))?;
        let mut s: Summary = serde_json::from_value(out).context("reading the summary")?;
        s.model = v["modelUsage"].as_object().and_then(|m| m.keys().next().cloned()).unwrap_or_else(|| self.model.clone());
        s.generated_at = crate::db::now();
        Ok(s)
    }

    /// Answer a question from the library's notes. The agent can read, search and list files
    /// under `root` and nothing else; it cites papers as `[[key]]`.
    pub fn ask(&self, question: &str, catalog: &[String], root: &Path) -> Result<String> {
        let mut cmd = self.command(root);
        cmd.arg("--tools").arg("Read,Grep,Glob").arg("--allowed-tools").arg("Read Grep Glob").arg("--append-system-prompt").arg(
            "You answer questions about a personal library of scientific papers. Each paper has a Markdown note in notes/<key>.md \
             (summary, findings, methods, tags, links) and its full text in text/<key>.md. Search and read them to answer. \
             Ground every claim in the library and cite papers inline as [[key]]. If the library does not contain the answer, say so \
             plainly. Answer in well-structured Markdown, concise but complete; write math as LaTeX in $...$ or $$...$$. Do not modify any files.",
        );
        let mut prompt = String::from("Library catalog (key | year | title | tags | tldr):\n");
        for line in catalog.iter().take(600) {
            prompt.push_str(line);
            prompt.push('\n');
        }
        prompt.push_str("\nQuestion: ");
        prompt.push_str(question);
        let v = self.run(cmd, &prompt)?;
        Ok(v["result"].as_str().unwrap_or_default().trim().to_string())
    }
}
