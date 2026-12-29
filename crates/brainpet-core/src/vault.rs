use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use crate::{error::Result, store::Note};

/// Append a note to the daily Markdown file `vault/YYYY-MM-DD.md`.
///
/// Format:
/// ```text
/// # 2026-12-07
///
/// - 09:30 #dev Cek optimasi query SQLite
/// ```
pub fn append_note(vault_dir: &Path, note: &Note) -> Result<PathBuf> {
    let date = note.created_at.format("%Y-%m-%d").to_string();
    let path = vault_dir.join(format!("{date}.md"));
    let is_new = !path.exists();

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    let mut entry = String::new();
    if is_new {
        entry.push_str(&format!("# {date}\n\n"));
    }

    let mut lines = note.content.lines();
    let first = lines.next().unwrap_or_default();
    entry.push_str(&format!(
        "- {} #{} {}\n",
        note.created_at.format("%H:%M"),
        note.tag,
        first
    ));
    // Indent continuation lines so multi-line notes stay inside the list item.
    for line in lines {
        entry.push_str(&format!("  {line}\n"));
    }

    file.write_all(entry.as_bytes())?;
    Ok(path)
}
