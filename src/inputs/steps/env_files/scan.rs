//! The search behind `env_files.rs` (#529): a file's text mentions `$GITHUB_PATH`,
//! `$GITHUB_ENV`, `$BASH_ENV` or a workflow command (`::add-path::`), or names a file that does,
//! or runs a task runner whose files do, or a script by a path cigen can't build. The set of
//! files seen bounds the walk, however deep.

use crate::inputs::paths::{mentions_env_file, resolve};
use std::collections::BTreeSet;
use std::path::Path;

/// Programs that read files of their own in the directory they run in.
const RUNNERS: &[&str] = &[
    "make", "gmake", "rake", "rails", "just", "task", "npm", "pnpm", "yarn", "bun",
];

/// Extensions of scripts a shell or an interpreter runs.
const SCRIPTS: &[&str] = &[
    ".sh", ".bash", ".zsh", ".ksh", ".pl", ".py", ".rb", ".js", ".mjs", ".cjs", ".ts", ".mk",
    ".ps1",
];

/// Spellings of a script's or an action's own directory, and of the workspace.
const OWN_DIR: &[&str] = &[
    "$(cd \"$(dirname \"$0\")\" && pwd)",
    "$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)",
    "$(dirname \"${BASH_SOURCE[0]}\")",
    "$(dirname \"$BASH_SOURCE\")",
    "$(dirname \"$0\")",
    "$(dirname $0)",
    "${BASH_SOURCE%/*}",
    "${0%/*}",
    "${GITHUB_ACTION_PATH}",
    "$GITHUB_ACTION_PATH",
    "${{ github.action_path }}",
    "${{github.action_path}}",
];
const WORKSPACE: &[&str] = &[
    "${GITHUB_WORKSPACE}",
    "$GITHUB_WORKSPACE",
    "${{ github.workspace }}",
    "${{github.workspace}}",
];

/// Whether `text` writes an environment file or prints a workflow command that changes one.
pub(super) fn writes(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    mentions_env_file(text) || lower.contains("::add-path::") || lower.contains("::set-env ")
}

/// `bytes` read as UTF-16, little-endian, then big-endian.
fn utf16(bytes: &[u8]) -> String {
    let units = |big: bool| -> Vec<u16> {
        (bytes.as_chunks::<2>().0.iter())
            .map(|pair| match big {
                true => u16::from_be_bytes([pair[0], pair[1]]),
                false => u16::from_le_bytes([pair[0], pair[1]]),
            })
            .collect()
    };
    String::from_utf16_lossy(&units(false)) + &String::from_utf16_lossy(&units(true))
}

pub(super) struct Scan<'r> {
    pub root: &'r Path,
    pub seen: BTreeSet<String>,
}

impl Scan<'_> {
    /// Whether the project file `relative` writes an environment file (`writes`), isn't text,
    /// or reaches one that does.
    pub fn file(&mut self, relative: &str) -> bool {
        self.reached(relative, true)
    }

    /// [`Scan::file`] for a file the step names (`named`) or one reached through another. A
    /// file that isn't UTF-8 counts as a write when named; one a script merely mentions (more
    /// often an image or a fixture, `spec/fixtures/files/a.png`) only when its bytes hold one
    /// of the names.
    fn reached(&mut self, relative: &str, named: bool) -> bool {
        if !self.seen.insert(relative.to_string()) {
            return false;
        }
        let bytes = match crate::tree::read(self.root, Path::new(relative)) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return false,
            Err(_) => return true,
        };
        let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
        // Not UTF-8, or holding NULs: a Latin-1 script, a UTF-16 PowerShell one (whose ASCII is
        // UTF-8 with a NUL after each letter), a compiled helper, a `.jar` or `.pyc`. Its bytes
        // are searched as Latin-1 and as UTF-16, and the names it holds followed.
        let text = String::from_utf8_lossy(&bytes);
        let utf8 = matches!(text, std::borrow::Cow::Borrowed(_));
        (named && !utf8)
            || writes(&text)
            || ((!utf8 || text.contains('\0')) && writes(&utf16(&bytes)))
            || self.text(dir, &text, true)
    }

    /// Whether `text`, run from `dir`, names a file that writes one, runs a task runner whose
    /// files do, or (when `nested`, a file cigen doesn't read with the shell grammar) runs a
    /// script by a path built from a value cigen can't see (`. "$D/setup.sh"`).
    pub fn text(&mut self, dir: &str, text: &str, nested: bool) -> bool {
        let text = own_dirs_replaced(dir, text);
        let words: Vec<&str> = (text
            .split(|c: char| c.is_whitespace() || "\"'`;&|<>(),[]{}".contains(c)))
        .flat_map(|word| {
            word.split_once('=')
                .map_or(word, |(_, value)| value)
                .split(':')
        })
        .filter(|word| !word.is_empty() && !word.starts_with('-'))
        .collect();
        if nested
            && words
                .iter()
                .any(|word| word.contains('$') && SCRIPTS.iter().any(|ext| word.ends_with(ext)))
        {
            return true;
        }
        let named: BTreeSet<String> = (words.iter())
            .filter(|word| !word.contains('$'))
            .flat_map(|word| [resolve(dir, word), resolve("", word)])
            .flatten()
            .filter(|path| !path.starts_with('/') && !path.starts_with(".."))
            .collect();
        if named.iter().any(|file| self.reached(file, false)) {
            return true;
        }
        let runners: BTreeSet<&str> = (words.iter())
            .map(|word| word.rsplit('/').next().unwrap_or(word))
            .filter(|word| RUNNERS.contains(word))
            .collect();
        if runners.is_empty() {
            return false;
        }
        // Where a runner may run: here, the root, and any directory the text names (`cd sub`,
        // `npm --prefix sub`, `make -C sub`, `npm -w packages/a`).
        let mut dirs = BTreeSet::from([dir.to_string(), String::new()]);
        dirs.extend(
            named
                .into_iter()
                .filter(|path| crate::tree::is_dir(self.root, Path::new(path)).unwrap_or(false)),
        );
        let files: Vec<String> = (dirs.iter())
            .flat_map(|dir| {
                runners
                    .iter()
                    .flat_map(|runner| self.runner_files(dir, runner))
            })
            .collect();
        files.iter().any(|file| self.reached(file, false))
    }

    /// The files `runner` reads in `dir` without being told.
    fn runner_files(&self, dir: &str, runner: &str) -> Vec<String> {
        let names: &[&str] = match runner {
            "make" | "gmake" => &["Makefile", "makefile", "GNUmakefile"],
            "rake" | "rails" => &["Rakefile", "rakefile", "Rakefile.rb"],
            "just" => &["justfile", "Justfile", ".justfile"],
            "task" => &[
                "Taskfile.yml",
                "Taskfile.yaml",
                "taskfile.yml",
                "taskfile.yaml",
            ],
            _ => &["package.json"],
        };
        let mut files: Vec<String> = names.iter().filter_map(|name| resolve(dir, name)).collect();
        // rake imports `rakelib/*.rake`, and Rails `lib/tasks/**/*.rake`.
        if matches!(runner, "rake" | "rails") {
            for tasks in ["rakelib", "lib/tasks"] {
                let Some(tasks) = resolve(dir, tasks) else {
                    continue;
                };
                let under =
                    crate::tree::files_under(self.root, Path::new(&tasks)).unwrap_or_default();
                files.extend(under.iter().map(|path| crate::pathspec::slash(path)));
            }
        }
        files
    }
}

/// `text` with each spelling of the script's own directory (`$(dirname "$0")`, an action's
/// `$GITHUB_ACTION_PATH`) and of the workspace put as a path, and each variable set to one of
/// them (`D="$(dirname "$0")"`) too.
fn own_dirs_replaced(dir: &str, text: &str) -> String {
    let own = if dir.is_empty() { "." } else { dir };
    let mut text = text.to_string();
    for spelling in OWN_DIR {
        text = text.replace(spelling, own);
    }
    for spelling in WORKSPACE {
        text = text.replace(spelling, ".");
    }
    let assigned: Vec<String> = (text.lines())
        .filter_map(|line| {
            let line = line
                .trim()
                .trim_start_matches("export ")
                .trim_start_matches("local ");
            let (name, value) = line.split_once('=')?;
            let value = value.trim().trim_matches('"');
            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            (plain && !name.is_empty() && (value == own || value == ".")).then(|| name.to_string())
        })
        .collect();
    for name in assigned {
        let path = if text.contains(&format!("{name}={own}"))
            || text.contains(&format!("{name}=\"{own}\""))
        {
            own
        } else {
            "."
        };
        text = text
            .replace(&format!("${{{name}}}"), path)
            .replace(&format!("${name}"), path);
    }
    text
}
