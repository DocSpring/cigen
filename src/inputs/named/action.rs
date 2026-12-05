//! What an action's metadata may reach outside its own directory, which cigen doesn't follow:
//! a path built from the action path that climbs with `..`, and a JavaScript or Docker action
//! whose script or Dockerfile lies outside the directory. Each makes the job unhashable.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::path::{Component, Path};

/// The action's own directory, however a step names it.
static ACTION_PATH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)github\.action_path|GITHUB_ACTION_PATH").expect("a valid regex"));

/// A `..` path component: not part of a longer name (`a..b`, `...`, `{1..3}`).
static PARENT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:^|[^\w.])\.\.(?:[^\w.]|$)").expect("a valid regex"));

/// Why the metadata `text` may reach outside the action's directory through its action path:
/// it names the action path anywhere (in a step, an `env:` value or a `working-directory`) and
/// holds a `..` component anywhere. Spacing, quoting and spelling don't matter.
pub(super) fn escapes(text: &str) -> Option<&'static str> {
    (ACTION_PATH.is_match(text) && PARENT.is_match(text))
        .then_some("names its action path and a `..` path, which may reach outside its directory")
}

/// Why a JavaScript or Docker action's `runs` reaches outside its directory: the runner joins
/// `main`, `pre`, `post` and a Dockerfile `image` to the action directory without bounding them,
/// and builds a Dockerfile with its own directory as the context.
pub(super) fn runs_outside(runs: &Value) -> Option<&'static str> {
    let Value::Object(runs) = runs else {
        return None;
    };
    for key in ["main", "pre", "post", "image"] {
        let Some(path) = runs.get(key) else {
            continue;
        };
        let Some(path) = path.as_str() else {
            return Some("has a `runs` path that isn't text");
        };
        if key == "image" && path.starts_with("docker://") {
            continue;
        }
        if !inside(path) {
            return Some("runs a file outside its directory");
        }
    }
    None
}

/// Whether `path`, joined to a directory, stays inside it.
fn inside(path: &str) -> bool {
    let mut depth = 0usize;
    for component in Path::new(&path.replace('\\', "/")).components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return false,
        }
    }
    depth > 0
}

#[cfg(test)]
mod tests {
    use super::{escapes, runs_outside};

    #[test]
    fn the_action_path_beside_any_parent_component_escapes() {
        for text in [
            "run: sh ${{ github.action_path }}/../shared.sh",
            "run: sh ${{github.action_path}}/../../../shared/s.sh",
            "run: sh \"$GITHUB_ACTION_PATH\"/../../../shared/s.sh",
            "run: sh $GITHUB_ACTION_PATH/../x",
            "run: sh ${GITHUB_ACTION_PATH}/../x",
            "run: sh ${{ GITHUB.ACTION_PATH }}/..\\x",
            "working-directory: ${{ github.action_path }}\nrun: sh ../../../shared/s.sh",
            "env:\n  D: ${{ github.action_path }}\nrun: cd \"$D\" && cd .. && sh x",
        ] {
            assert!(escapes(text).is_some(), "{text}");
        }
        for text in [
            "run: sh ${{ github.action_path }}/run.sh",
            "run: sh ../shared.sh",
            "run: echo ... a..b {1..3} $GITHUB_ACTION_PATH/x",
        ] {
            assert!(escapes(text).is_none(), "{text}");
        }
    }

    #[test]
    fn a_script_or_dockerfile_outside_the_directory_escapes() {
        let runs = |yaml: &str| {
            serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(yaml).unwrap()).unwrap()
        };
        for yaml in [
            "{using: node20, main: ../../../shared/index.js}",
            "{using: node20, main: dist/index.js, post: ../post.js}",
            "{using: node20, main: dist/../../x.js}",
            "{using: docker, image: ../../../shared/Dockerfile}",
            "{using: docker, image: /etc/Dockerfile}",
            "{using: node20, main: .}",
            "{using: node20, main: [x]}",
        ] {
            assert!(runs_outside(&runs(yaml)).is_some(), "{yaml}");
        }
        for yaml in [
            "{using: node20, main: dist/index.js, pre: ./setup.js}",
            "{using: docker, image: Dockerfile}",
            "{using: docker, image: 'docker://alpine:3'}",
            "{using: composite, steps: []}",
        ] {
            assert!(runs_outside(&runs(yaml)).is_none(), "{yaml}");
        }
    }
}
