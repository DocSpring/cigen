//! Which kinds of action hash: only a composite or a Docker one, with its files inside its
//! directory.

use super::inside;
use serde_json::Value;

/// Why an action's `runs` makes it unhashable. Only a composite or Docker action hashes: a
/// JavaScript action's files are read by Node, whatever their names. A Docker action's
/// `entrypoint` must be a shell, or left to the image, and the runner joins a Dockerfile `image`
/// to the action directory without bounding it (and builds it with that directory as the
/// context).
pub(in crate::inputs::named) fn runs_unhashable(runs: &Value) -> Option<&'static str> {
    let Value::Object(runs) = runs else {
        return Some("has no `runs` mapping");
    };
    match runs.get("using").and_then(Value::as_str) {
        Some("composite") => {}
        Some("docker") => {
            for key in ["entrypoint", "pre-entrypoint", "post-entrypoint"] {
                let shell =
                    |entrypoint: &str| matches!(entrypoint.rsplit('/').next(), Some("sh" | "bash"));
                if runs
                    .get(key)
                    .is_some_and(|value| !value.as_str().is_some_and(shell))
                {
                    return Some(
                        "sets a Docker entrypoint other than `sh` or `bash`, which may read its \
                         files as another language",
                    );
                }
            }
        }
        Some(using) if using.starts_with("node") => {
            return Some("is a JavaScript action, whose files Node reads whatever their names");
        }
        _ => return Some("isn't a composite or Docker action"),
    }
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
