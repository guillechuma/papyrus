//! Stage complete files beside their destination. A failed write never publishes a partial file.

use crate::library::PdfConflict;
use crate::Library;
use anyhow::Result;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) struct StagedFile(PathBuf);

impl Library {
    pub(crate) fn stage(&self, folder: &Path, bytes: &[u8]) -> Result<StagedFile> {
        let path = folder.join(format!(".{}.tmp", self.db.new_uid()?));
        let mut file = fs::File::create_new(&path)?;
        let staged = StagedFile(path);
        file.write_all(bytes)?;
        Ok(staged)
    }
}

impl StagedFile {
    /// Link rather than rename: even a concurrent writer cannot replace an existing original.
    pub(crate) fn publish_pdf(&self, destination: &Path, bytes: &[u8]) -> Result<()> {
        match fs::hard_link(&self.0, destination) {
            Ok(()) => Ok(()),
            // Retrying after a failed commit can find the complete file already in place.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if fs::read(destination)? == bytes { Ok(()) } else { Err(PdfConflict.into()) }
            }
            Err(e) => Err(e.into()),
        }
    }

    pub(crate) fn replace(&self, destination: &Path) -> std::io::Result<()> {
        fs::rename(&self.0, destination)
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
