//! What `uv.lock` says about packages in the repository: each path dependency (`source = {
//! editable = "libs/core" }`, `path`, `directory`, a workspace member's `virtual`) is a folder
//! whose metadata uv reads when it installs. A change to one (a new dependency) must rerun the
//! job, so its `pyproject.toml`, `setup.py` and `setup.cfg` are inputs.
use crate::modules::paths;
use anyhow::{Result, bail};
use regex::Regex;
use std::sync::LazyLock;

static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"source\s*=\s*\{\s*(?:editable|path|directory|virtual)\s*=\s*"([^"]*)""#)
        .expect("a valid pattern")
});

/// The files a path dependency's build reads its metadata from.
const METADATA: &[&str] = &["pyproject.toml", "setup.py", "setup.cfg"];

/// Input patterns, relative to the project root, for the metadata of the lockfile's path
/// dependencies. A source is relative to `path`, the lockfile's folder.
pub(super) fn path_inputs(text: &str, lockfile: &str, path: &str) -> Result<Vec<String>> {
    let mut inputs = Vec::new();
    for found in SOURCE.captures_iter(text) {
        let source = &found[1];
        let Some(dir) = paths::relative(path, source) else {
            bail!(
                "`{lockfile}` has a path dependency at `{source}`, outside the repository, so cigen can't hash it; move it into the repository"
            );
        };
        if dir.contains(['*', '?', '[', '{', '!', '\\']) {
            bail!(
                "`{lockfile}` has a path dependency at `{dir}`, whose name would read as a pattern in the job's inputs; rename the folder"
            );
        }
        if dir == path {
            continue;
        }
        // A local wheel or source archive: uv.lock records its hash, and the file is the input.
        if [
            ".whl", ".tar.gz", ".tgz", ".zip", ".tar.bz2", ".tar.xz", ".tar.zst",
        ]
        .iter()
        .any(|end| dir.ends_with(end))
        {
            inputs.push(paths::anchored(".", &dir));
            continue;
        }
        for file in METADATA {
            inputs.push(paths::anchored(&dir, file));
        }
    }
    inputs.sort();
    inputs.dedup();
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_dependencies_metadata_are_inputs() {
        let text = r#"
[[package]]
name = "demo"
source = { editable = "." }

[[package]]
name = "core"
source = { editable = "libs/core" }

[[package]]
name = "shared"
source = { directory = "../shared" }

[[package]]
name = "local-wheel"
source = { path = "wheels/x-1.0-py3-none-any.whl" }

[[package]]
name = "local-sdist"
source = { path = "dist/y-2.0.tar.zst" }

[[package]]
name = "requests"
source = { registry = "https://pypi.org/simple" }
"#;
        let inputs = path_inputs(text, "app/uv.lock", "app").unwrap();
        assert_eq!(
            inputs,
            [
                "app/dist/y-2.0.tar.zst",
                "app/libs/core/pyproject.toml",
                "app/libs/core/setup.cfg",
                "app/libs/core/setup.py",
                "app/wheels/x-1.0-py3-none-any.whl",
                "shared/pyproject.toml",
                "shared/setup.cfg",
                "shared/setup.py",
            ]
        );
    }

    #[test]
    fn outside_the_repository_is_an_error() {
        let text = "source = { path = \"../../elsewhere\" }\n";
        assert!(path_inputs(text, "app/uv.lock", "app").is_err());
    }
}
