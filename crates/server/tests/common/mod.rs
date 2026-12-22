//! What the server tests share: a PDF with words to read, and a stand-in reader.

#![allow(dead_code)]

use serde_json::json;
use std::path::PathBuf;
use std::sync::OnceLock;

/// A one-page PDF with enough words to be read.
pub fn pdf() -> Vec<u8> {
    pdf_saying("")
}

/// The same, with a line of its own at the top.
pub fn pdf_saying(first: &str) -> Vec<u8> {
    let words = "Seed and extend aligners map short reads against a reference genome quickly and accurately";
    let mut content = String::from("BT /F1 9 Tf 40 760 Td 11 TL\n");
    if !first.is_empty() {
        content.push_str(&format!("({first}) '\n"));
    }
    for i in 0..40 {
        content.push_str(&format!("(Line {i}: {words}.) '\n"));
    }
    content.push_str("ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
    out
}

/// Settings for this test process whose reader is a shell script standing in for `claude`:
/// it answers every request with the same reading and the same answer. Set once, before any
/// thread reads the environment; every test calls this first.
pub fn stand_in_reader() -> PathBuf {
    static CONFIG: OnceLock<PathBuf> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("papyrus-reader-{}-{}", std::env::args().next().unwrap_or_default().rsplit('/').next().unwrap_or("t"), std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let reply = json!({
                "result": "BWA-MEM is the fastest of the aligners tested [li2013].",
                "structured_output": {
                    "title": "Aligning reads with BWA-MEM",
                    "authors": ["Heng Li"],
                    "year": 2013,
                    "tldr": "Seed and extend alignment of short and long reads.",
                    "summary": "A reading.",
                    "tags": ["alignment"],
                },
                "modelUsage": { "stand-in": { "outputTokens": 10 } },
            });
            let script = dir.join("claude");
            std::fs::write(&script, format!("#!/bin/sh\ncat > /dev/null\ncat <<'EOF'\n{reply}\nEOF\n")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let config = dir.join("config.json");
            std::fs::write(&config, json!({ "claude_path": script }).to_string()).unwrap();
            // SAFETY: inside the OnceLock, before any test thread has read the environment:
            // every test calls this first, and the others wait here until it is done.
            unsafe { std::env::set_var("PAPYRUS_CONFIG", &config) };
            config
        })
        .clone()
}
