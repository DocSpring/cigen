//! Turning the words of a step into project files: which directories a step's paths may start
//! from, and how a path resolves from one of them.

mod guard;
mod moves;
mod shell;
mod strict;
pub(in crate::inputs) use strict::complete;
pub(in crate::inputs) use strict::folders;
pub(in crate::inputs) use strict::loads_module;
pub(in crate::inputs) use strict::only_read;

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Component, Path};

pub(super) use guard::{lines_joined, may_change_directory, normalize, templates_restored};
pub(super) use moves::{Move, Shell, cd_moves};
pub(in crate::inputs) use shell::group_end;
pub(super) use shell::{SEPARATORS, UNREADABLE, shell_tokens, unquote};
pub(in crate::inputs) use strict::literal_words;
pub(in crate::inputs) use strict::script_arguments;
pub(super) use strict::{
    Carried, EarlierStep, Left, Made, Placed, Restore, UNSECURE_COMMANDS, after_earlier_step,
    climbs_out, download_outside, mentions_env_file, restored_prefix, script_writes_read,
    strict_moves_after, wrapper_safe,
};
pub(super) use strict::{
    Node, THROUGH_LINK, after_hooks, installs_packages, package_download, package_name,
    runs_unseen, text_installs_hooks, text_runs_git,
};
pub(crate) use strict::{download_run, leaves_outside, refusal_hint, variable_changes_commands};

/// Stands for the project root at the start of a path: the workspace written as an expression
/// or a variable becomes this, so the path resolves from the root wherever the step is.
pub(super) const ROOT: &str = "/:workspace:";

/// Where a directory a step names is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    /// A directory in the project (`""` for the root).
    Inside(String),
    /// Somewhere cigen can't tell, or outside the project, from where a later path could lead
    /// back in: an expression, a variable, a glob, a command's output, an absolute or home path,
    /// a runner's temporary directory, a drive letter, or a path that leaves the project.
    Unknown,
}

/// GitHub's workspace as an expression (case-insensitive, as expressions are) or a variable.
static GITHUB_WORKSPACE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i:\$\{\{\s*github\.workspace\s*\}\})|\$\{GITHUB_WORKSPACE\}|\$GITHUB_WORKSPACE\b",
    )
    .expect("a valid regex")
});

/// How a provider names the project root and the paths around it.
#[derive(Debug, Clone, Default)]
pub(super) struct Rules {
    /// On CircleCI: the spellings of the job's `working_directory`, where the project is checked
    /// out (`~/project`, `$HOME/project`, `/home/circleci/project`), longest first. Any other
    /// home or absolute path is unknown there, as it may lead back into the checkout.
    circleci: Option<Vec<String>>,
    /// The job runs in a container on GitHub Actions, where `RUNNER_TEMP` is `/__w/_temp`.
    pub(super) container: bool,
    /// The names of the job's command inputs with `name:` (#806): an image reference made of
    /// them is one the hash fills in.
    pub(super) command_inputs: std::collections::BTreeSet<String>,
    /// The values the step's literal `env:` gives variables, for a database client's SQL only
    /// (#980): `Walk::sql_env` keeps only those nothing may have changed by the time the step's
    /// text runs.
    pub(super) sql_env: std::collections::BTreeMap<String, String>,
}

impl Rules {
    /// The rules for a job, with its CircleCI `working_directory` when it runs on CircleCI.
    pub(super) fn new(circleci_working_directory: Option<&str>) -> Self {
        let circleci = circleci_working_directory.map(|dir| {
            let dir = dir.trim_end_matches('/');
            let below_home = ["~/", "$HOME/", "${HOME}/", "/home/circleci/"]
                .iter()
                .find_map(|home| dir.strip_prefix(home));
            let mut spellings = match below_home {
                Some(rest) => vec![
                    format!("~/{rest}"),
                    format!("$HOME/{rest}"),
                    format!("${{HOME}}/{rest}"),
                    format!("/home/circleci/{rest}"),
                ],
                None => vec![dir.to_string()],
            };
            spellings.sort_by_key(|spelling| std::cmp::Reverse(spelling.len()));
            spellings
        });
        Self {
            circleci,
            container: false,
            command_inputs: Default::default(),
            sql_env: Default::default(),
        }
    }

    /// The temporary directories a write may go to besides `/tmp`, as prefixes: `RUNNER_TEMP`
    /// by name, and `/__w/_temp/` in a container job, where it's `RUNNER_TEMP` (#564 review).
    pub(super) fn temporary(&self) -> Vec<&'static str> {
        let mut dirs = vec!["/tmp/", "$RUNNER_TEMP/", "${RUNNER_TEMP}/"];
        if self.container {
            dirs.push("/__w/_temp/");
        }
        dirs
    }

    /// Whether the job runs on CircleCI.
    pub(super) fn circleci(&self) -> bool {
        self.circleci.is_some()
    }

    /// Whether `path` (absolute or from home) is CircleCI's working directory or a folder that
    /// holds it, however the working directory is spelled: a mount of `/tmp` holds the project
    /// when it's checked out to `/tmp/project`.
    pub(super) fn holds_working_directory(&self, path: &str) -> bool {
        let parts = |path: &str| -> Vec<String> {
            path.split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .map(str::to_string)
                .collect()
        };
        let path = parts(path);
        self.circleci
            .iter()
            .flatten()
            .any(|spelling| parts(spelling).starts_with(&path))
    }

    /// Whether `path` (absolute or from home) is inside CircleCI's working directory, however
    /// it's spelled (`~/project/x`, `/home/circleci/project/x`).
    pub(super) fn in_working_directory(&self, path: &str) -> bool {
        let parts = |path: &str| -> Vec<String> {
            path.split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .map(str::to_string)
                .collect()
        };
        let path = parts(path);
        self.circleci
            .iter()
            .flatten()
            .any(|spelling| path.starts_with(&parts(spelling)))
    }

    /// `word` (quotes already removed) with the workspace, however it's written, as [`ROOT`].
    pub(super) fn rooted(&self, word: &str) -> String {
        let mut word = GITHUB_WORKSPACE.replace_all(word, ROOT).into_owned();
        // The repository's top level, as git gives it, is the root too.
        for toplevel in [
            "$(git rev-parse --show-toplevel)",
            "`git rev-parse --show-toplevel`",
        ] {
            word = replace_prefix(&word, toplevel);
        }
        for spelling in self.circleci.iter().flatten() {
            word = replace_prefix(&word, spelling);
        }
        word
    }

    /// A directory a step names (a `working-directory`, a `cd` target), already
    /// [`Rules::rooted`], starting from `base`. Only a plain path is placed: one from the root
    /// ([`ROOT`]) or relative, with nothing to expand and staying in the project.
    pub(super) fn directory(&self, base: &str, text: &str) -> Place {
        let text = text.trim();
        let rest = text.strip_prefix(ROOT).unwrap_or(text);
        // An absolute path (not from the root) doesn't join: `join` gives None.
        let unplaceable =
            rest.contains(['$', '`', '~', '*', '?', '[', '{', ':', '<', '>']) || text.is_empty();
        if unplaceable {
            return Place::Unknown;
        }
        join(base, text).map_or(Place::Unknown, Place::Inside)
    }
}

/// `word` with `prefix` replaced by [`ROOT`] where it starts the word (or follows `=` or `:`)
/// and a `/` or the end follows it.
fn replace_prefix(word: &str, prefix: &str) -> String {
    let mut out = String::new();
    let mut rest = word;
    while let Some(at) = rest.find(prefix) {
        out.push_str(&rest[..at]);
        let after = &rest[at + prefix.len()..];
        let starts_word = out.is_empty() || out.ends_with(['=', ':']);
        if starts_word && (after.is_empty() || after.starts_with('/')) {
            out.push_str(ROOT);
        } else {
            out.push_str(prefix);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The words of a step's text: split on whitespace, quotes and shell punctuation, so
/// `FOO=1 ./bin/run --config=ci/a.yml` gives `./bin/run` and `ci/a.yml`.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "'\"`;|&()<>=,{}[]".contains(c))
        .filter(|word| !word.is_empty())
}

/// A word as a path inside the project, or None for absolute paths and paths that leave it.
pub(crate) fn project_path(word: &str) -> Option<String> {
    resolve("", word)
}

/// Whether reading `path` from `dir` (both inside the project under `root`) steps back with `..`
/// out of a symbolic link: the kernel follows the link first and goes back from where it leads,
/// so the name cigen resolves isn't where the path goes. A path that goes on through a link the
/// job made (`made`, project paths) counts too, `..` or not: it may lead anywhere (#560 review).
/// A made link everywhere: an archive extracted at the project root, or where cigen can't tell,
/// may put a link at any name (#588), so any path with a folder in it may go through one.
pub(super) const ANYWHERE: &str = "\u{0}";

pub(super) fn pops_a_link(root: &Path, dir: &str, path: &str, made: &BTreeSet<String>) -> bool {
    readings(path)
        .iter()
        .any(|path| pops(root, dir, path, made))
}

/// A path as each shell may read it: as written, where a backslash is a character of the name
/// (bash, `"tools\run.sh"` is one file), and with backslashes as separators (Windows). cigen
/// takes both, so a file either shell would use is hashed.
fn readings(path: &str) -> Vec<String> {
    let mut readings = vec![path.to_string()];
    if path.contains('\\') {
        readings.push(path.replace('\\', "/"));
    }
    readings
}

fn pops(root: &Path, dir: &str, path: &str, made: &BTreeSet<String>) -> bool {
    // A path outside the project, or an option, goes through no link an extraction left in it.
    let anywhere = made.contains(ANYWHERE)
        && !((path.starts_with('/') && !path.starts_with(ROOT)) || path.starts_with(['~', '-']));
    let (dir, path) = match path.strip_prefix(ROOT) {
        Some(rest) => ("", rest.trim_start_matches('/')),
        None => (dir, path),
    };
    let mut parts: Vec<String> = (dir.split('/'))
        .filter(|part| !part.is_empty())
        .map(String::from)
        .collect();
    let made_before =
        // Made links are kept lowercased: a disk that ignores case (macOS, Windows) reads
        // `a/b/UP` as `a/b/up` (#580).
        |parts: &[String]| {
            (!parts.is_empty() && anywhere)
                || (1..=parts.len()).any(|n| made.contains(&parts[..n].join("/").to_lowercase()))
        };
    if made_before(&parts[..parts.len().saturating_sub(1)]) {
        return true;
    }
    for component in Path::new(&path).components() {
        if made_before(&parts) {
            return true;
        }
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::ParentDir => {
                // A `..` after a link climbs from where it leads, so it can't be placed; one a
                // sparse checkout left out counts, and a failed question counts as a link.
                if !parts.is_empty()
                    && crate::tree::is_link(root, Path::new(&parts.join("/"))).unwrap_or(true)
                {
                    return true;
                }
                parts.pop();
            }
            _ => {}
        }
    }
    false
}

/// `word` as a path inside the project when it starts from `dir` (itself a path inside the
/// project, `""` for the root), with `..` resolved. None for an absolute path, one that leaves
/// the project, or one that resolves to the root itself.
pub(super) fn resolve(dir: &str, word: &str) -> Option<String> {
    join(dir, &word.replace('\\', "/")).filter(|path| !path.is_empty())
}

/// [`resolve`] for each way a shell may read `word` ([`readings`]): a backslash as a character
/// of the name, and as a Windows separator.
pub(super) fn resolve_each(dir: &str, word: &str) -> Vec<String> {
    readings(word)
        .iter()
        .filter_map(|path| join(dir, path).filter(|path| !path.is_empty()))
        .collect()
}

/// [`resolve_each`] for a directory, such as a Docker build's context: `""` for the root itself.
pub(super) fn resolve_dir_each(dir: &str, word: &str) -> Vec<String> {
    readings(word)
        .iter()
        .filter_map(|path| join(dir, path))
        .collect()
}

/// `path` from `dir`, both inside the project, `..` resolved; `""` for the root. A path that
/// starts with [`ROOT`] starts from the root. A backslash is a character of a name here.
fn join(dir: &str, path: &str) -> Option<String> {
    let (dir, path) = match path.strip_prefix(ROOT) {
        Some(rest) => ("", rest.trim_start_matches('/')),
        None => (dir, path),
    };
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for component in Path::new(&path).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
}

mod above;

#[cfg(test)]
mod tests;
