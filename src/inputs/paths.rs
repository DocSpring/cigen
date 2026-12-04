//! Turning the words of a step into project files: which directories a step's paths may start
//! from, and how a path resolves from one of them.

mod shell;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_yaml::Mapping;
use std::path::{Component, Path};

pub(super) use shell::{cd_targets, shell_tokens, unquote};

/// Stands for the project root at the start of a path: the workspace written as an expression
/// or a variable becomes this, so the path resolves from the root wherever the step is.
pub(super) const ROOT: &str = "/:workspace:";

/// Where a directory a step names is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    /// A directory in the project (`""` for the root).
    Inside(String),
    /// Outside the project: a runner's temporary directory, or (on GitHub) an absolute path or
    /// the home directory. Project files aren't reached from there.
    Outside,
    /// Somewhere cigen can't tell: an expression, a variable, a glob, a command's output, a
    /// path that leaves the project, or (on CircleCI) a home or absolute path.
    Unknown,
}

/// GitHub's workspace as an expression (case-insensitive, as expressions are) or a variable.
static GITHUB_WORKSPACE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i:\$\{\{\s*github\.workspace\s*\}\})|\$\{GITHUB_WORKSPACE\}|\$GITHUB_WORKSPACE\b",
    )
    .expect("a valid regex")
});

/// Variables that name a directory outside the project.
const OUTSIDE_VARIABLES: &[&str] = &["RUNNER_TEMP", "RUNNER_TOOL_CACHE", "TMPDIR"];

/// How a provider names the project root and the paths around it.
#[derive(Debug, Clone, Default)]
pub(super) struct Rules {
    /// On CircleCI: the spellings of the job's `working_directory`, where the project is checked
    /// out (`~/project`, `$HOME/project`, `/home/circleci/project`), longest first. Any other
    /// home or absolute path is unknown there, as it may lead back into the checkout.
    circleci: Option<Vec<String>>,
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
        Self { circleci }
    }

    pub(super) fn is_circleci(&self) -> bool {
        self.circleci.is_some()
    }

    /// `word` (quotes already removed) with the workspace, however it's written, as [`ROOT`].
    pub(super) fn rooted(&self, word: &str) -> String {
        let mut word = GITHUB_WORKSPACE.replace_all(word, ROOT).into_owned();
        for spelling in self.circleci.iter().flatten() {
            word = replace_prefix(&word, spelling);
        }
        word
    }

    /// A directory a step names (a `working-directory`, a `cd` target), already
    /// [`Rules::rooted`], starting from `base`.
    pub(super) fn directory(&self, base: &str, text: &str) -> Place {
        let text = text.trim();
        if text.starts_with(ROOT) {
            return join(base, text).map_or(Place::Unknown, Place::Inside);
        }
        if text.is_empty() {
            return Place::Outside;
        }
        let leading = variable(text);
        if let Some((name, rest)) = leading
            && OUTSIDE_VARIABLES.contains(&name)
            && (rest.is_empty() || rest.starts_with('/'))
        {
            return Place::Outside;
        }
        let home = leading.is_some_and(|(name, rest)| {
            name == "HOME" && (rest.is_empty() || rest.starts_with('/'))
        });
        if home || text == "~" || text.starts_with("~/") || text.starts_with('/') {
            return if self.is_circleci() {
                Place::Unknown
            } else {
                Place::Outside
            };
        }
        if text.contains(['$', '`', '~', '*', '?', '[', '{']) {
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

/// A leading `$NAME` or `${NAME}`, as the name and what follows it.
fn variable(text: &str) -> Option<(&str, &str)> {
    if let Some(rest) = text.strip_prefix("${") {
        return rest.split_once('}');
    }
    let rest = text.strip_prefix('$')?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then(|| rest.split_at(end))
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

/// `word` as a path inside the project when it starts from `dir` (itself a path inside the
/// project, `""` for the root), with `..` resolved. None for an absolute path, one that leaves
/// the project, or one that resolves to the root itself.
pub(super) fn resolve(dir: &str, word: &str) -> Option<String> {
    join(dir, word).filter(|path| !path.is_empty())
}

/// `path` from `dir`, both inside the project, `..` resolved; `""` for the root. A path that
/// starts with [`ROOT`] starts from the root, and a Windows path's backslashes are separators.
fn join(dir: &str, path: &str) -> Option<String> {
    let (dir, path) = match path.strip_prefix(ROOT) {
        Some(rest) => ("", rest.trim_start_matches('/')),
        None => (dir, path),
    };
    let path = path.replace('\\', "/");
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

/// GitHub's `defaults.run.working-directory` in a `github:` block.
pub(super) fn default_working_directory(block: Option<&Mapping>, rules: &Rules) -> Option<Place> {
    let value = block?
        .get("defaults")?
        .get("run")?
        .get("working-directory")?;
    Some(match value.as_str() {
        Some(text) => rules.directory("", &rules.rooted(&unquote(text))),
        None => Place::Unknown,
    })
}

#[cfg(test)]
mod tests;
