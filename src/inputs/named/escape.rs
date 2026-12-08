//! Whether a local action's files may reach outside its directory.

use super::action;
use anyhow::Result;
use std::path::Path;

/// Why a text file in the action directory `dir`, links followed, may reach outside it
/// (`action::file_escapes`). `metadata` names the action.yml read, which isn't checked
/// again as text. Any file but a shell script or a `Dockerfile` makes the action unhashable.
pub(super) fn files_escape(dir: &Path, metadata: &str) -> Result<Option<String>> {
    // Every file it finds can only make the action unhashable (it runs), so ignored ones count.
    for entry in walkdir::WalkDir::new(dir) // tree: see above
        .follow_links(true)
        .sort_by_file_name()
    {
        let Ok(entry) = entry else {
            return Ok(Some("holds a link cigen can't follow".into()));
        };
        // tree: as above
        if !entry.file_type().is_file() || entry.path() == dir.join(metadata) {
            continue;
        }
        let file = entry
            .path()
            .strip_prefix(dir)?
            .to_string_lossy()
            .replace('\\', "/");
        // tree: as above
        let Some(text) = action::readable(entry.path(), &std::fs::read(entry.path())?) else {
            return Ok(Some(format!(
                "has a file, `{file}`, that isn't a shell script cigen can read for paths \
                 (only `action.yml`, `.sh` or `sh`/`bash` scripts and a `Dockerfile` are)"
            )));
        };
        if action::file_escapes(&text, dir) {
            return Ok(Some(format!(
                "has a file, `{file}`, that computes a path (`..`, `$0`, `BASH_SOURCE`, …) or \
                 uses its action path other than as a literal file under it"
            )));
        }
    }
    Ok(None)
}
