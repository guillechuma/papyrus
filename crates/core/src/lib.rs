//! Papyrus's engine: the library on disk (SQLite + Markdown notes), finding papers from a DOI,
//! reading PDFs with Darkline, and the agent (Claude Code or pi) that summarizes and links them.

pub mod agent;
pub mod answers;
pub mod archive;
pub mod backup;
pub mod contents;
pub mod bibimport;
pub mod db;
pub mod extract;
pub mod fetch;
pub mod homebase;
pub mod library;
pub mod linked;
pub mod merge;
pub mod model;
pub mod figures;
pub mod note;
mod note_file;
pub mod pages;
pub mod queue;
pub mod sources;
mod staged;
pub mod sync;

pub use agent::Harness;
pub use answers::{Conversation, Turn};
pub use archive::{ExportReport, ImportReport};
pub use library::{Comparison, Config, EFFORTS, Library, ProseFont, config_path, default_root, expand};
pub use model::{Collection, Feed, FeedItem, Highlight, Link, LinkView, Paper, ReadState, Reference, Status, Summary, SummaryVersion, TagCount};
