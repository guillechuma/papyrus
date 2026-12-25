//! Backups of a home base's library, kept on another machine.
//!
//! [`back_up`] asks the home base for a copy of its index and for the files it lacks, and keeps
//! them as `<folder>/<date>/`, a library folder like any other: to put one back, it takes the
//! place of the home base's. A file that is as it was in the backup before is copied from there,
//! which on a Mac's disk takes no more room. Old backups go once there are more than are kept.

use crate::db;
use crate::homebase::HomeBase;
use crate::library::Library;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The folders of a library that are backed up; its index comes besides.
const FOLDERS: &[&str] = &["pdfs", "text", "figures", "notes", "comparisons", "answers", "inbox"];

/// Where the index is, in a library and so in a backup.
const INDEX: &str = ".papyrus/library.db";

/// How many times a backup is tried when the library changes under it.
const TRIES: usize = 3;

/// A file of the library, for a backup to compare with the one it has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub path: String,
    pub size: u64,
    /// When it was last modified, in nanoseconds since 1970.
    pub modified: u64,
}

/// What a backup came to.
#[derive(Clone, Debug, Default)]
pub struct Backup {
    pub folder: PathBuf,
    pub papers: usize,
    pub files: usize,
    /// Of the files, those fetched, and their size with the index's.
    pub fetched: usize,
    pub bytes: u64,
    /// How many older backups were removed.
    pub removed: usize,
}

/// Whether `rel` names a file that is backed up: inside one of [`FOLDERS`], none of it hidden.
pub fn belongs(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() >= 2 && FOLDERS.contains(&parts[0]) && parts.iter().all(|p| !p.is_empty() && !p.starts_with('.') && !p.contains(['\\', '\0'])) && !rel.ends_with(".tmp") && !rel.ends_with(".part")
}

fn modified(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

impl Library {
    /// Every file of the library that is backed up.
    pub fn stored_files(&self) -> Result<Vec<Stored>> {
        let mut found = Vec::new();
        let mut folders: Vec<String> = FOLDERS.iter().map(|f| f.to_string()).collect();
        while let Some(folder) = folders.pop() {
            let path = self.root.join(&folder);
            if !path.is_dir() {
                continue;
            }
            for e in std::fs::read_dir(&path).with_context(|| format!("reading {}", path.display()))? {
                let e = e?;
                let Some(rel) = e.file_name().to_str().map(|n| format!("{folder}/{n}")).filter(|rel| belongs(rel)) else { continue };
                // One removed just now is no longer part of the library.
                let Ok(meta) = e.metadata() else { continue };
                if meta.is_dir() {
                    folders.push(rel);
                } else if meta.is_file() {
                    found.push(Stored { path: rel, size: meta.len(), modified: modified(&meta) });
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }
}

/// The backups in `folder`, oldest first.
pub fn backups(folder: &Path) -> Vec<PathBuf> {
    // Named as [`back_up`] names them, "2026-12-22-140512": nothing else there is touched.
    let ours = |n: &str| n.len() == 17 && n.bytes().enumerate().all(|(i, b)| if matches!(i, 4 | 7 | 10) { b == b'-' } else { b.is_ascii_digit() });
    let mut v: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(ours))
        .map(|e| e.path())
        .filter(|p| p.join(INDEX).is_file())
        .collect();
    v.sort();
    v
}

/// How long ago the newest backup in `folder` was made.
pub fn age(folder: &Path) -> Option<Duration> {
    let made = std::fs::metadata(backups(folder).pop()?.join(INDEX)).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(made).unwrap_or_default())
}

/// Copy the home base's library into a new folder of `folder`, and keep the newest `keep`.
pub fn back_up(home: &HomeBase, folder: &Path, keep: usize) -> Result<Backup> {
    ensure!(keep > 0, "Keep at least one backup");
    std::fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    let part = folder.join(format!(".part-{}", std::process::id()));
    let mut tried = 0;
    let made = loop {
        let _ = std::fs::remove_dir_all(&part);
        tried += 1;
        match copy(home, &part, backups(folder).last().map(PathBuf::as_path)) {
            Err(e) if tried < TRIES && e.is::<Moved>() => {}
            r => break r,
        }
    };
    let mut made = made.inspect_err(|_| drop(std::fs::remove_dir_all(&part)))?;
    made.folder = folder.join(db::local_time("%Y-%m-%d-%H%M%S")?);
    std::fs::rename(&part, &made.folder).with_context(|| format!("naming {}", made.folder.display()))?;
    let all = backups(folder);
    for old in &all[..all.len().saturating_sub(keep)] {
        std::fs::remove_dir_all(old).with_context(|| format!("removing {}", old.display()))?;
        made.removed += 1;
    }
    Ok(made)
}

/// The library changed while it was copied, so that the copy doesn't hold together.
#[derive(Debug)]
struct Moved(String);

impl std::fmt::Display for Moved {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "The library changed while it was backed up: {}", self.0)
    }
}

impl std::error::Error for Moved {}

fn copy(home: &HomeBase, to: &Path, last: Option<&Path>) -> Result<Backup> {
    let mut made = Backup::default();
    let index = to.join(INDEX);
    std::fs::create_dir_all(index.parent().expect("a folder"))?;
    ensure!(home.download("/v1/backup/library.db", &index)?, "The home base doesn't give out its index");
    made.bytes = std::fs::metadata(&index)?.len();
    let papers = db::check_copy(&index).context("checking the copy of the index")?;
    made.papers = papers.len();
    for f in FOLDERS {
        std::fs::create_dir_all(to.join(f))?;
    }
    for f in home.stored_files()? {
        // It comes from another machine: no path of its leads out of the backup.
        ensure!(belongs(&f.path), "{} is no file of a library", f.path);
        let dst = to.join(&f.path);
        std::fs::create_dir_all(dst.parent().expect("a folder"))?;
        let before = last.map(|l| l.join(&f.path)).filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == f.size && modified(&m) == f.modified));
        match before {
            Some(p) => drop(std::fs::copy(&p, &dst).with_context(|| format!("copying {}", p.display()))?),
            None => {
                if !home.download(&format!("/v1/backup/file?path={}", crate::homebase::encode(&f.path)), &dst)? {
                    bail!(Moved(format!("{} is gone", f.path)));
                }
                made.fetched += 1;
                made.bytes += f.size;
            }
        }
        if std::fs::metadata(&dst)?.len() != f.size {
            bail!(Moved(format!("{} has another size", f.path)));
        }
        let file = std::fs::File::options().write(true).open(&dst)?;
        file.set_modified(UNIX_EPOCH + Duration::from_nanos(f.modified))?;
        made.files += 1;
    }
    for (key, pdf) in papers {
        // One the home base itself has lost is not for the backup to refuse.
        if let Some(pdf) = pdf.filter(|p| belongs(p) && !to.join(p).is_file())
            && home.download(&format!("/v1/backup/file?path={}", crate::homebase::encode(&pdf)), &to.join(&pdf))?
        {
            return Err(anyhow!(Moved(format!("the PDF of {key} came later"))));
        }
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_librarys_own_files_are_backed_up() {
        for ok in ["pdfs/li2013.pdf", "figures/li2013/fig1.png", "comparisons/a vs b.md", "inbox/New paper.pdf"] {
            assert!(belongs(ok), "{ok}");
        }
        for bad in ["", "pdfs", "pdfs/", "/etc/passwd", "../x", "pdfs/../../x", "pdfs/.hidden", ".papyrus/library.db", "other/x", "notes/a.md.tmp", "pdfs/a\\b"] {
            assert!(!belongs(bad), "{bad}");
        }
    }
}
