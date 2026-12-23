//! What is printed, and how a command ends.

use papyrus_core::homebase::is_unreachable;
use serde_json::{Value, json};
use std::fmt;
use std::io::Write;

/// Print a line. When nobody reads on (`| head`), stop quietly.
pub fn say(line: impl fmt::Display) {
    if writeln!(std::io::stdout(), "{line}").is_err() {
        std::process::exit(0);
    }
}

pub fn say_json(v: &Value) {
    say(serde_json::to_string_pretty(v).unwrap_or_default());
}

/// How a command ends (see the help).
pub const DONE: u8 = 0;
pub const FAILED: u8 = 1;
pub const TYPED_WRONG: u8 = 2;
pub const NOT_FOUND: u8 = 3;
pub const AWAY: u8 = 4;
pub const NOT_YET: u8 = 5;

/// An error with an exit status of its own.
#[derive(Debug)]
pub struct Fail {
    pub exit: u8,
    pub message: String,
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fail {}

pub fn fail(exit: u8, message: impl Into<String>) -> anyhow::Error {
    Fail { exit, message: message.into() }.into()
}

pub fn not_found(message: impl Into<String>) -> anyhow::Error {
    fail(NOT_FOUND, message)
}

/// Say what went wrong. Returns the exit status.
pub fn report(e: &anyhow::Error, as_json: bool) -> u8 {
    let exit = match e.downcast_ref::<Fail>() {
        Some(f) => f.exit,
        None if is_unreachable(e) => AWAY,
        None => FAILED,
    };
    let code = match exit {
        TYPED_WRONG => "usage",
        NOT_FOUND => "not_found",
        AWAY => "home_base_unreachable",
        NOT_YET => "not_yet",
        _ => "failed",
    };
    if as_json {
        say_json(&json!({ "error": { "code": code, "message": format!("{e:#}") } }));
    } else {
        eprintln!("{e:#}");
    }
    exit
}
