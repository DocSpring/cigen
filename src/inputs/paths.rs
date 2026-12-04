//! Turning the words of a step into project files: which directories a step's paths may start
//! from, and how a path resolves from one of them.

use serde_yaml::Mapping;
use std::path::{Component, Path};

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

/// A directory a step names (a `working-directory`, a `cd` target), starting from `base`, as a
/// project directory (`""` for the root). None when cigen can't tell where it is: an
/// expression, a variable, a home or absolute path, or one outside the project.
pub(super) fn directory(base: &str, text: &str) -> Option<String> {
    let text = text.trim();
    if text.contains("${{") || text.contains('$') || text.starts_with('~') {
        return None;
    }
    join(base, text)
}

/// `path` from `dir`, both inside the project, `..` resolved; `""` for the root.
fn join(dir: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for component in Path::new(path).components() {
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

/// What `cd` and `pushd` move to in `text`, as written.
pub(super) fn cd_targets(text: &str) -> Vec<&str> {
    let words: Vec<&str> = words(text).collect();
    words
        .windows(2)
        .filter(|pair| matches!(pair[0], "cd" | "pushd"))
        .map(|pair| pair[1])
        .collect()
}

/// GitHub's `defaults.run.working-directory` in a `github:` block, as a project directory.
pub(super) fn default_working_directory(block: Option<&Mapping>) -> Option<String> {
    let value = block?
        .get("defaults")?
        .get("run")?
        .get("working-directory")?;
    directory("", value.as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_dot_dot_inside_the_project() {
        assert_eq!(
            resolve("tools/sub", "../check.sh").as_deref(),
            Some("tools/check.sh")
        );
        assert_eq!(
            resolve("tools", "./check.sh").as_deref(),
            Some("tools/check.sh")
        );
        assert_eq!(resolve("tools", "../../outside"), None);
        assert_eq!(resolve("tools", ".."), None);
        assert_eq!(resolve("", "/etc/passwd"), None);
    }

    #[test]
    fn places_directories_cigen_can_tell() {
        assert_eq!(directory("", "tools").as_deref(), Some("tools"));
        assert_eq!(directory("tools/sub", "..").as_deref(), Some("tools"));
        assert_eq!(directory("tools", "..").as_deref(), Some(""));
        assert_eq!(directory("", "."), Some(String::new()));
        for unknown in ["$HOME", "~/x", "${{ matrix.dir }}", "/opt/x", "../outside"] {
            assert_eq!(directory("", unknown), None, "{unknown}");
        }
        assert_eq!(
            cd_targets("cd tools && sh check.sh; pushd ./web/app"),
            ["tools", "./web/app"]
        );
    }
}
