//! Questions asked of the library and their answers: a conversation is one Markdown file in
//! `answers/`, which any other app can read too.
//!
//! ```text
//! ---
//! asked: 1766650000
//! ---
//!
//! <!-- question -->
//! > Which methods handle few replicates?
//!
//! DESeq2 shrinks ... [[love2014moderated]].
//! ```

use crate::db::now;
use crate::library::Library;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

const QUESTION: &str = "<!-- question -->";

/// The most of a conversation that goes with a follow-up, in bytes; the latest turns are kept.
const EARLIER: usize = 60_000;

/// A question and its answer, in Markdown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub question: String,
    pub answer: String,
}

/// A saved conversation: a question, and those that followed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub path: PathBuf,
    /// When the last question was answered.
    pub asked: i64,
    pub turns: Vec<Turn>,
}

impl Conversation {
    /// What [`Library::save_answer`] wrote, or nothing for another file.
    fn parse(doc: &str, path: PathBuf) -> Option<Conversation> {
        let (head, body) = doc.strip_prefix("---\n")?.split_once("\n---\n")?;
        let asked = head.lines().find_map(|l| l.strip_prefix("asked:"))?.trim().parse().ok()?;
        let mut turns: Vec<Turn> = Vec::new();
        let mut asking = false;
        for line in body.lines() {
            if line == QUESTION {
                turns.push(Turn::default());
                asking = true;
                continue;
            }
            let Some(t) = turns.last_mut() else { continue };
            let quoted = line.strip_prefix('>').filter(|_| asking);
            asking = quoted.is_some();
            let (to, line) = match quoted {
                Some(q) => (&mut t.question, q.strip_prefix(' ').unwrap_or(q)),
                None => (&mut t.answer, line),
            };
            to.push_str(line);
            to.push('\n');
        }
        for t in &mut turns {
            t.question = t.question.trim().to_string();
            t.answer = t.answer.trim().to_string();
        }
        (!turns.is_empty()).then_some(Conversation { path, asked, turns })
    }

    fn markdown(&self) -> String {
        let mut doc = format!("---\nasked: {}\n---\n", self.asked);
        for t in &self.turns {
            let question: Vec<String> = t.question.trim().lines().map(|l| format!("> {l}")).collect();
            // A line that would start another question can't be part of an answer.
            let answer: Vec<&str> = t.answer.trim().lines().filter(|l| *l != QUESTION).collect();
            doc.push_str(&format!("\n{QUESTION}\n{}\n\n{}\n", question.join("\n"), answer.join("\n")));
        }
        doc
    }

    /// The first question, which names the conversation.
    pub fn title(&self) -> &str {
        self.turns.first().map_or("", |t| &t.question)
    }
}

const FOLLOWS: &str = "This follows up on an earlier conversation. Answer only the question above; what was said before is:";

/// What a question is about, without what [`follow_up`] tells the reader.
pub(crate) fn about(question: &str) -> String {
    question.replacen(FOLLOWS, "", 1)
}

/// `question` with the conversation it follows, for a reader that remembers nothing.
pub fn follow_up(question: &str, earlier: &[Turn]) -> String {
    let mut said: Vec<String> = Vec::new();
    let mut size = 0;
    for t in earlier.iter().rev() {
        let turn = format!("Question: {}\n\nAnswer: {}\n", t.question, t.answer);
        size += turn.len();
        // The last one always goes: it is what the question is most likely about.
        if size > EARLIER && !said.is_empty() {
            break;
        }
        said.push(turn);
    }
    if said.is_empty() {
        return question.to_string();
    }
    said.reverse();
    format!("{question}\n\n{FOLLOWS}\n\n{}", said.join("\n"))
}

/// A file name from a question: its first words.
fn slug(question: &str) -> String {
    let mut out = String::new();
    for w in question.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if !out.is_empty() && out.len() + w.len() > 60 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.extend(w.chars().take(40).flat_map(char::to_lowercase));
    }
    if out.is_empty() { "question".into() } else { out }
}

impl Library {
    fn answers_dir(&self) -> PathBuf {
        self.root.join("answers")
    }

    /// Save an answer: in the conversation at `to`, or as a new one.
    pub fn save_answer(&self, to: Option<&Path>, turn: Turn) -> Result<Conversation> {
        let had = to.and_then(|p| Conversation::parse(&std::fs::read_to_string(p).ok()?, p.to_path_buf()));
        let mut c = match (had, to) {
            (Some(c), _) => c,
            // Deleted while the question was being answered: the answer starts one anew.
            (None, _) => Conversation { path: self.answer_path(&slug(&turn.question), |_| false)?, asked: 0, turns: Vec::new() },
        };
        c.turns.push(turn);
        c.asked = now();
        self.stage(&self.answers_dir(), c.markdown().as_bytes())?.replace(&c.path)?;
        Ok(c)
    }

    /// The saved conversations, the latest first.
    pub fn answers(&self) -> Vec<Conversation> {
        let Ok(dir) = std::fs::read_dir(self.answers_dir()) else { return Vec::new() };
        let mut all: Vec<Conversation> = dir
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .filter_map(|p| Conversation::parse(&std::fs::read_to_string(&p).ok()?, p))
            .collect();
        all.sort_by(|a, b| b.asked.cmp(&a.asked).then_with(|| a.path.cmp(&b.path)));
        all
    }

    /// Delete a saved conversation. One that is gone already is fine.
    pub fn remove_answer(&self, path: &Path) -> Result<()> {
        ensure!(path.parent() == Some(self.answers_dir().as_path()), "{} is no saved answer", path.display());
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("removing {}", path.display())),
            _ => Ok(()),
        }
    }

    /// Where a conversation called `name` goes: `name.md`, or `name-2.md` and so on where that is
    /// another one, which `same` tells from what a file says.
    pub(crate) fn answer_path(&self, name: &str, same: impl Fn(&str) -> bool) -> Result<PathBuf> {
        std::fs::create_dir_all(self.answers_dir())?;
        crate::library::free_path(&self.answers_dir(), name, same)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(q: &str, a: &str) -> Turn {
        Turn { question: q.into(), answer: a.into() }
    }

    fn lib(name: &str) -> Library {
        let root = std::env::temp_dir().join(format!("papyrus-answers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Library { db: crate::db::Db::open(&root.join("l.db")).unwrap(), root, config: Default::default() }
    }

    #[test]
    fn conversations_are_kept_continued_and_deleted() {
        let l = lib("kept");
        assert!(l.answers().is_empty());
        // Lines, quotes and rules of Markdown come back as they were.
        let first = turn("Which methods?\n\n> quoted: \"few\" replicates", "> DESeq2 says\n\n---\n\n## So\n\n[[love2014]].");
        let a = l.save_answer(None, first.clone()).unwrap();
        let b = l.save_answer(None, turn("Which methods?", "Another.")).unwrap();
        assert_ne!(a.path, b.path, "the same words asked again are another conversation");
        let next = turn("And edgeR?", "It too.");
        l.save_answer(Some(&a.path), next.clone()).unwrap();
        let all = l.answers();
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().find(|c| c.path == a.path).unwrap().turns, [first, next]);

        std::fs::write(l.root.join("answers/mine.md"), "My own file").unwrap();
        l.remove_answer(&a.path).unwrap();
        l.remove_answer(&a.path).unwrap();
        assert_eq!(l.answers(), [b]);
        assert!(l.root.join("answers/mine.md").exists());
        assert!(l.remove_answer(&l.root.join("l.db")).is_err(), "nothing else is deleted");

        // Deleted while a follow-up was being answered.
        assert_eq!(l.save_answer(Some(&a.path), turn("More?", "Yes.")).unwrap().turns.len(), 1);
        std::fs::remove_dir_all(&l.root).unwrap();
    }

    #[test]
    fn an_answer_cannot_forge_a_question() {
        let l = lib("forge");
        let c = l.save_answer(None, turn("Q", "a\n<!-- question -->\n> not asked\nb")).unwrap();
        let read = l.answers();
        assert_eq!(read[0].turns.len(), 1);
        assert_eq!((read[0].title(), read[0].asked), ("Q", c.asked));
        std::fs::remove_dir_all(&l.root).unwrap();
    }

    #[test]
    fn a_follow_up_brings_the_latest_of_the_conversation() {
        assert_eq!(follow_up("Why?", &[]), "Why?");
        let long = "x".repeat(EARLIER);
        let q = follow_up("Why?", &[turn("Oldest", "gone"), turn("Older", &long), turn("Last", "kept")]);
        assert!(q.starts_with("Why?\n") && q.contains("Question: Last") && !q.contains("Older"), "{}", &q[..200.min(q.len())]);
        let q = follow_up("Why?", &[turn("One", "1"), turn("Two", "2")]);
        assert!(q.find("One").unwrap() < q.find("Two").unwrap());
        assert!(follow_up("Why?", &[turn("Huge", &long)]).contains("Huge"));
    }

    #[test]
    fn names_are_plain_and_short() {
        assert_eq!(slug("What's ../new? In RNA-seq"), "what-s-new-in-rna-seq");
        assert_eq!(slug("¿?"), "question");
        assert!(slug(&"word ".repeat(80)).len() <= 64 && slug(&"é".repeat(500)).len() <= 80);
    }
}
