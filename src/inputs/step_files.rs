//! The words of a step's text, and a word as a path inside the project.

use std::path::{Component, Path};

/// The words of a step's text: split on whitespace, quotes and shell punctuation, so
/// `FOO=1 ./bin/run --config=ci/a.yml` gives `./bin/run` and `ci/a.yml`.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "'\"`;|&()<>=,{}[]".contains(c))
        .filter(|word| !word.is_empty())
}

/// A word as a path inside the project, or None for absolute paths and paths that leave it.
pub(crate) fn project_path(word: &str) -> Option<String> {
    let path = Path::new(word.strip_prefix("./").unwrap_or(word));
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
