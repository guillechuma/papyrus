//! What can be typed. The help of every command comes from here.

use clap::{Args, Parser, Subcommand, ValueEnum};
use papyrus_core::{ReadState, Status};

const ABOUT: &str = "Papyrus from a terminal, a script or an agent: search, read, add and organize papers.";

const AFTER: &str = "\
Papers are named by their citation key (li2013aligning), as `list`, `search` and `add` give it.

With --json, a command prints one JSON value on standard output, and an error is
{\"error\": {\"code\", \"message\"}}. Progress and warnings go to standard error.

Exit status:
  0  done
  1  it failed, or a paper asked for with --wait couldn't be read
  2  the command was typed wrong, or a deletion lacks --yes
  3  no such paper, tag, collection…
  4  the home base can't be reached (edits are kept, and sent at the next sync)
  5  --timeout passed; the reading goes on

The library is $PAPYRUS_HOME or ~/Papyrus. With a home base set, adding, reading, asking and
comparing happen there, and edits are sent to it at once. What is shown is this computer's copy:
add --sync to bring it up to date first.

Agents: run `papyrus-cli skill` for a guide.";

#[derive(Parser)]
#[command(name = "papyrus-cli", version, about = ABOUT, after_help = AFTER, arg_required_else_help = true, disable_help_subcommand = true)]
pub struct Cli {
    /// Print JSON
    #[arg(long, global = true)]
    pub json: bool,
    /// Bring this copy up to date with the home base first (does nothing without one)
    #[arg(long = "sync", global = true)]
    pub fresh: bool,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Args, Clone, Copy)]
pub struct Wait {
    /// Wait until the papers have been read (without a home base this always waits)
    #[arg(long)]
    pub wait: bool,
    /// Stop waiting after this many seconds; the reading goes on
    #[arg(long, value_name = "SECONDS", default_value_t = 1800)]
    pub timeout: u64,
}

#[derive(Args, Clone, Copy)]
pub struct Yes {
    /// Really delete; without it, only say what would go
    #[arg(long)]
    pub yes: bool,
}

#[derive(Subcommand)]
pub enum Cmd {
    // Look.
    /// List papers, newest first
    List(Filter),
    /// Print papers' notes: the reading, tags, links, your notes and highlights
    Show {
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Search titles, authors, tags, readings, notes, highlights and full texts, best match first
    ///
    /// To see the passages of the papers' own text, use `text --find`.
    Search {
        #[arg(required = true)]
        words: Vec<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Print a paper's full text, or find words in the text of one or every paper
    Text {
        #[arg(required_unless_present = "find")]
        key: Option<String>,
        /// Only these pages: 4, or 3-6
        #[arg(long, value_parser = pages, value_name = "PAGES", conflicts_with = "find")]
        pages: Option<(u32, u32)>,
        /// Show the passages that hold these words, with their page
        #[arg(long, value_name = "WORDS")]
        find: Option<String>,
        /// At most this many passages
        #[arg(long, default_value_t = 20, requires = "find")]
        limit: usize,
    },
    /// List a paper's figures: caption, page and image file
    Figures {
        #[arg(required = true)]
        keys: Vec<String>,
        /// Find them in the PDF again
        #[arg(long)]
        again: bool,
    },
    /// Print where a paper's PDF is on this computer, fetching it if needed
    Pdf { key: String },
    /// Print a paper's references, and which of them are in the library
    Refs { key: String },
    /// Print BibTeX, for these papers or all
    Bib { keys: Vec<String> },
    /// Say how the library stands: papers, the home base, the reading queue, what waits to be sent
    Status,

    // Add and read.
    /// Look for a paper to add, by its title or some words of it and an author
    Find {
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Add papers by DOI, arXiv id, link or PDF file; they are read next
    Add {
        #[arg(required = true, value_name = "DOI|ARXIV|LINK|PDF")]
        inputs: Vec<String>,
        #[command(flatten)]
        wait: Wait,
    },
    /// Read papers that were imported without being read (all of them if none are named)
    Read {
        keys: Vec<String>,
        #[command(flatten)]
        wait: Wait,
    },
    /// Try again papers that failed
    Retry {
        #[arg(required = true)]
        keys: Vec<String>,
        #[command(flatten)]
        wait: Wait,
    },
    /// Read a paper again from its saved text, with another model or thinking level if given
    Reread {
        key: String,
        model: Option<String>,
        effort: Option<String>,
        #[command(flatten)]
        wait: Wait,
    },
    /// Wait until papers have been read
    Wait {
        #[arg(required = true)]
        keys: Vec<String>,
        /// Stop waiting after this many seconds; the reading goes on
        #[arg(long, value_name = "SECONDS", default_value_t = 1800)]
        timeout: u64,
    },
    /// The home base's reading queue: what is being read and what waits
    Queue {
        #[command(subcommand)]
        cmd: Option<QueueCmd>,
    },

    // Ask.
    /// Ask a question across the library; the answer cites papers by key (takes a minute or so)
    ///
    /// The answer is saved: see `answers`.
    Ask {
        #[arg(required = true)]
        question: Vec<String>,
        /// Go on with a saved conversation, by its number in `answers`
        #[arg(long, value_name = "NUMBER")]
        follow_up: Option<usize>,
    },
    /// The questions asked before, with their answers
    Answers {
        #[command(subcommand)]
        cmd: Option<AnswerCmd>,
    },
    /// Compare papers side by side (takes a minute or so)
    Compare {
        #[arg(required = true, num_args = 2..)]
        keys: Vec<String>,
        /// What to look at above all
        #[arg(long, value_name = "WORDS", conflicts_with = "words")]
        focus: Option<String>,
        /// The focus can also go here
        #[arg(last = true, value_name = "FOCUS")]
        words: Vec<String>,
    },
    /// The saved comparisons
    Comparisons {
        #[command(subcommand)]
        cmd: Option<ComparisonCmd>,
    },

    // Organize.
    /// Mark how far you are with papers
    Mark { key: String, state: Mark },
    /// Star papers
    Star {
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Take the star off papers
    Unstar {
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// List tags by use
    Tags,
    /// Tag papers, or change a tag everywhere
    Tag {
        #[command(subcommand)]
        cmd: TagCmd,
    },
    /// List collections
    Collections,
    /// Make and fill collections
    Collection {
        #[command(subcommand)]
        cmd: CollectionCmd,
    },
    /// Print your notes on a paper, or change them (`-` reads the text from standard input)
    Notes {
        key: String,
        /// Add this after what is there
        #[arg(long, value_name = "TEXT", conflicts_with = "set", allow_hyphen_values = true)]
        append: Option<String>,
        /// Replace them with this
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        set: Option<String>,
    },
    /// Mark passages of a paper, with comments
    Highlight {
        #[command(subcommand)]
        cmd: HighlightCmd,
    },
    /// Remove papers, with their PDF, reading, notes and figures, from every device
    Remove {
        #[arg(required = true)]
        keys: Vec<String>,
        #[command(flatten)]
        yes: Yes,
    },
    /// Followed topics and the new papers they found
    Feed {
        #[command(subcommand)]
        cmd: Option<FeedCmd>,
    },

    // The library.
    /// Add every new PDF of a folder, or the papers of a .papyrus, .bib or .ris file
    Import { path: String },
    /// Export papers (all by default) with their readings to a .papyrus file
    Export {
        file: String,
        keys: Vec<String>,
        /// Leave out notes, highlights, stars and reading status
        #[arg(long)]
        papers_only: bool,
    },
    /// Send edits to the home base and take in its changes
    Sync {
        /// This home base instead of the one in the settings
        #[arg(long, value_name = "NAME")]
        home_base: Option<String>,
    },
    /// Copy the home base's library into a new dated folder
    Backup {
        folder: String,
        /// How many to keep
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..))]
        keep: u32,
        /// Do nothing if there is one from the last 20 hours
        #[arg(long)]
        daily: bool,
    },
    /// Write every paper's Markdown file again
    RewriteNotes,
    /// Be this library's home base: read papers and answer its devices, until stopped
    Serve {
        #[arg(long, default_value_t = papyrus_server::DEFAULT_PORT)]
        port: u16,
        /// This machine's Tailscale address unless given (127.0.0.1 to try it locally)
        #[arg(long, value_name = "IP")]
        address: Option<std::net::IpAddr>,
    },
    /// Print the guide for agents, as a skill file
    Skill,
}

#[derive(Args, Default)]
pub struct Filter {
    /// With this tag (again for more: all must match)
    #[arg(long)]
    pub tag: Vec<String>,
    /// In this collection
    #[arg(long)]
    pub collection: Option<String>,
    /// Whether it has been read by Papyrus
    #[arg(long, value_parser = status, value_name = "ready|queued|fetching|extracting|summarizing|needs-pdf|failed|unread|busy")]
    pub status: Option<Statuses>,
    /// How far you are with it
    #[arg(long)]
    pub mark: Option<Mark>,
    /// Only starred papers
    #[arg(long)]
    pub starred: bool,
    /// Published this year, or in these: 2020, 2018-2022
    #[arg(long, value_parser = pages, value_name = "YEARS")]
    pub year: Option<(u32, u32)>,
    /// At most this many
    #[arg(long)]
    pub limit: Option<usize>,
}

/// The statuses one word stands for.
#[derive(Clone)]
pub struct Statuses(pub Vec<Status>);

fn status(s: &str) -> Result<Statuses, String> {
    if s == "busy" {
        return Ok(Statuses(vec![Status::Queued, Status::Fetching, Status::Extracting, Status::Summarizing]));
    }
    let v = Status::parse(s);
    if v.as_str() == s { Ok(Statuses(vec![v])) } else { Err("one of ready, queued, fetching, extracting, summarizing, needs-pdf, failed, unread, busy".into()) }
}

/// `4` or `3-6`.
fn pages(s: &str) -> Result<(u32, u32), String> {
    let n = |s: &str| s.trim().parse::<u32>().ok().filter(|n| *n > 0);
    let (a, b) = s.split_once(['-', '–']).unwrap_or((s, s));
    match (n(a), n(b)) {
        (Some(a), Some(b)) if a <= b => Ok((a, b)),
        _ => Err("a number, or a range such as 3-6".into()),
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Mark {
    ToRead,
    Reading,
    Read,
    None,
}

impl From<Mark> for ReadState {
    fn from(m: Mark) -> ReadState {
        match m {
            Mark::ToRead => ReadState::ToRead,
            Mark::Reading => ReadState::Reading,
            Mark::Read => ReadState::Read,
            Mark::None => ReadState::None,
        }
    }
}

#[derive(Subcommand)]
pub enum QueueCmd {
    /// Read no more papers until resumed
    Pause,
    /// Go on reading
    Resume,
    /// Read a waiting paper next
    Next { key: String },
    /// Stop reading a paper, or take it out of the queue
    Stop { key: String },
}

#[derive(Subcommand)]
pub enum AnswerCmd {
    /// Print one, by its number in the list
    Show { number: usize },
    /// Delete one, by its number in the list
    Delete {
        number: usize,
        #[command(flatten)]
        yes: Yes,
    },
}

#[derive(Subcommand)]
pub enum ComparisonCmd {
    /// Print one, by its number in the list
    Show { number: usize },
    /// Delete one, by its number in the list
    Delete {
        number: usize,
        #[command(flatten)]
        yes: Yes,
    },
}

#[derive(Subcommand)]
pub enum TagCmd {
    /// Tag papers
    Add {
        tag: String,
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Take a tag off papers
    Remove {
        tag: String,
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Rename a tag everywhere
    Rename { from: String, to: String },
    /// Take a tag off every paper
    Delete {
        tag: String,
        #[command(flatten)]
        yes: Yes,
    },
}

#[derive(Subcommand)]
pub enum CollectionCmd {
    /// Make an empty collection
    Create { name: String },
    /// Put papers in a collection, making it if needed
    Add {
        name: String,
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Take papers out of a collection
    Remove {
        name: String,
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Rename a collection
    Rename { from: String, to: String },
    /// Delete a collection; its papers stay
    Delete {
        name: String,
        #[command(flatten)]
        yes: Yes,
    },
}

#[derive(Subcommand)]
pub enum HighlightCmd {
    /// List a paper's highlights, with their ids
    List { key: String },
    /// Highlight a passage
    Add {
        key: String,
        /// The PDF's page, counting from 1
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        page: u32,
        /// The passage, word for word
        #[arg(long)]
        quote: String,
        #[arg(long, default_value = "")]
        comment: String,
    },
    /// Change a highlight's comment
    Comment { id: String, comment: String },
    /// Delete a highlight
    Delete {
        id: String,
        #[command(flatten)]
        yes: Yes,
    },
}

#[derive(Subcommand)]
pub enum FeedCmd {
    /// List the topics and their new papers
    List,
    /// Follow words on arXiv and the preprint servers
    Add {
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Follow everything new in a bioRxiv subject, narrowed by words after `--`
    Subject {
        #[arg(required = true)]
        subject: Vec<String>,
        #[arg(last = true)]
        words: Vec<String>,
    },
    /// Look for new papers now
    Check,
    /// Mark the new papers as seen
    Seen,
    /// Stop following a topic
    Delete {
        #[arg(required = true)]
        words: Vec<String>,
        #[command(flatten)]
        yes: Yes,
    },
}
