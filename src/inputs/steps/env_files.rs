//! Files a step runs that write an environment file (`$GITHUB_PATH`) where cigen can't read the
//! write (#523, #529): a file the step names, a file that one names in turn, a task runner's
//! default file (`make` a `Makefile`, `npm run` a `package.json`), and a local action's
//! `action.yml` and what its steps name. cigen searches their text for the variables' names.

use super::Walk;
use crate::inputs::paths::{mentions_env_file, resolve};
use std::collections::BTreeSet;
use std::path::Path;

/// How many files deep the search follows names: a script, what it names, what that names.
const DEPTH: usize = 3;

/// The files a task runner reads without being told, in the directory it runs in.
fn runner_files(program: &str) -> &'static [&'static str] {
    match program {
        "make" | "gmake" => &["Makefile", "makefile", "GNUmakefile"],
        "rake" => &["Rakefile", "rakefile", "Rakefile.rb"],
        "just" => &["justfile", "Justfile", ".justfile"],
        "task" => &[
            "Taskfile.yml",
            "Taskfile.yaml",
            "taskfile.yml",
            "taskfile.yaml",
        ],
        "npm" | "pnpm" | "yarn" | "bun" => &["package.json"],
        _ => &[],
    }
}

impl Walk<'_> {
    /// Notes for later steps that `relative`, a word of a step's `script` placed in the project,
    /// names a file that may write an environment file, or a task runner whose file may (#523,
    /// #529). One cigen can't read counts as one that does.
    pub(super) fn notes_env_file(&self, script: bool, root: &Path, relative: &str) {
        if !script || self.outside_written.borrow().env_file {
            return;
        }
        let (dir, word) = relative.rsplit_once('/').unwrap_or(("", relative));
        let mut files = vec![relative.to_string()];
        files.extend(
            runner_files(word)
                .iter()
                .filter_map(|file| resolve(dir, file)),
        );
        let mut seen = BTreeSet::new();
        if files
            .iter()
            .any(|file| writes_env_file(root, file, DEPTH, &mut seen))
        {
            self.outside_written.borrow_mut().env_file = true;
        }
    }

    /// Notes for later steps that the local action in `relative` may write an environment
    /// file: its `action.yml` or a file it names does (#529).
    pub(super) fn notes_action_env_file(&self, root: &Path, relative: &str) {
        let mut seen = BTreeSet::new();
        let writes = ["action.yml", "action.yaml"].iter().any(|name| {
            resolve(relative, name)
                .is_some_and(|file| writes_env_file(root, &file, DEPTH, &mut seen))
        });
        if writes {
            self.outside_written.borrow_mut().env_file = true;
        }
    }
}

/// Whether the project file `relative` mentions an environment file, or isn't text, or names
/// (from its own directory or the root) a file that does, `depth` files deep.
fn writes_env_file(root: &Path, relative: &str, depth: usize, seen: &mut BTreeSet<String>) -> bool {
    if !seen.insert(relative.to_string()) {
        return false;
    }
    let text = match crate::tree::read_to_string(root, Path::new(relative)) {
        Ok(Some(text)) => text,
        Ok(None) => return false,
        Err(_) => return true,
    };
    if mentions_env_file(&text) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
    let words = text.split(|c: char| c.is_whitespace() || "\"'`;&|<>()=,[]{}".contains(c));
    let named: BTreeSet<String> = words
        .filter(|word| !word.is_empty() && !word.contains("://") && !word.starts_with('-'))
        .flat_map(|word| [resolve(dir, word), resolve("", word)])
        .flatten()
        .filter(|path| !path.starts_with("..") && !path.starts_with('/'))
        .collect();
    (named.iter()).any(|file| writes_env_file(root, file, depth - 1, seen))
}
