//! `.tool-versions` (asdf, mise) as a pin for Node (`nodejs` or `node`) and Yarn (`yarn`). A
//! line names a tool and one or more versions; asdf and mise use the first, so cigen does too.
//! Text after `#` is a comment. A file without the tool's line doesn't pin it.
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

pub const FILE: &str = ".tool-versions";

/// The names asdf and mise give Node.
pub const NODE: &[&str] = &["nodejs", "node"];

/// The first version on the line for one of `tools` in `file`, or None when the file is absent
/// or has no such line.
pub fn read(root: &Path, file: &str, tools: &[&str]) -> Result<Option<String>> {
    let Some(text) = crate::tree::read_to_string(root, Path::new(file))? else {
        return Ok(None);
    };
    pin(&text, file, tools)
}

/// The nearest `.tool-versions` that pins one of `tools`, in `path`, else at the root, and the
/// version it pins.
pub fn find(root: &Path, path: &str, tools: &[&str]) -> Result<Option<(String, String)>> {
    let mut dirs = vec![path.to_string()];
    if path != "." {
        dirs.push(".".to_string());
    }
    for dir in dirs {
        let file = in_path(&dir, FILE);
        if let Some(version) = read(root, &file, tools)? {
            return Ok(Some((file, version)));
        }
    }
    Ok(None)
}

fn pin(text: &str, file: &str, tools: &[&str]) -> Result<Option<String>> {
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line.split_whitespace();
        let Some(tool) = words.next().filter(|tool| tools.contains(tool)) else {
            continue;
        };
        return match words.next() {
            Some(version) => Ok(Some(version.to_string())),
            None => bail!("`{file}` has a `{tool}` line with no version; add one"),
        };
    }
    Ok(None)
}

/// The version `actions/setup-node` reads from a `.tool-versions` given as `node-version-file`:
/// the first line that is a bare version or `node`/`nodejs` and one version, with nothing after
/// it (`/^(?:node(js)?\s+)?v?(?<version>[^\s]+)$/m`), else the whole file. It can't read a line
/// with a comment or a second version, so the module passes the version itself for those.
pub fn setup_node_reads(text: &str) -> String {
    for line in text.split(['\n', '\r']) {
        let candidate = match line.split_once(char::is_whitespace) {
            None => line,
            Some((tool, rest)) if NODE.contains(&tool) => rest.trim_start(),
            Some(_) => continue,
        };
        if candidate.is_empty() || candidate.contains(char::is_whitespace) {
            continue;
        }
        return match candidate.strip_prefix('v') {
            Some(rest) if !rest.is_empty() => rest.to_string(),
            _ => candidate.to_string(),
        };
    }
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_version_on_the_tools_line_counts_and_comments_do_not() {
        let text = "# pins\nruby 3.4.1\nnodejs 22.11.0 20.18.0 # LTS\nyarn 1.22.22\n";
        assert_eq!(pin(text, FILE, NODE).unwrap().as_deref(), Some("22.11.0"));
        assert_eq!(
            pin(text, FILE, &["yarn"]).unwrap().as_deref(),
            Some("1.22.22")
        );
        assert_eq!(pin("ruby 3.4.1\n# nodejs 22\n", FILE, NODE).unwrap(), None);
        assert_eq!(pin("node 24\n", FILE, NODE).unwrap().as_deref(), Some("24"));
        let error = pin("nodejs\n", FILE, NODE).unwrap_err().to_string();
        assert!(error.contains("a `nodejs` line with no version"), "{error}");
    }

    #[test]
    fn setup_node_reads_only_a_plain_line() {
        assert_eq!(setup_node_reads("ruby 3.4.1\nnodejs v22.11.0\n"), "22.11.0");
        assert_eq!(setup_node_reads("ruby 3.4.1\r\nnode 24\r\n"), "24");
        // A comment or a second version: no line matches, and setup-node takes the whole file.
        assert_eq!(setup_node_reads("nodejs 22 # LTS\n"), "nodejs 22 # LTS");
        assert_eq!(setup_node_reads("nodejs 22 20\n"), "nodejs 22 20");
    }
}
