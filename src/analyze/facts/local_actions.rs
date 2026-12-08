//! What the local composite actions a job uses (`uses: ./.github/actions/setup`) do in their own
//! steps, one level deep, so a rule can see a cache step inside one (#387). Read as workflows are:
//! only a regular file inside the repository, never through a link, at most
//! [`super::MAX_BYTES`].

use serde_json::{Value as Json, json};
use serde_yaml::Value;
use std::path::Path;

/// For a job's `step_uses`: each step of each local action it uses, as `{action, with}`, and the
/// local actions cigen couldn't read (a missing, linked or unparsable `action.yml`).
pub(super) fn local_actions(root: &Path, step_uses: &[&str]) -> (Vec<Json>, Vec<String>) {
    let mut steps = Vec::new();
    let mut unread = Vec::new();
    for uses in step_uses {
        let Some(dir) = uses.strip_prefix("./") else {
            continue;
        };
        match action_steps(root, dir) {
            Some(found) => steps.extend(found),
            None => unread.push((*uses).to_string()),
        }
    }
    (steps, unread)
}

/// The steps of the composite action in `dir` (from the root), or None when it can't be read.
fn action_steps(root: &Path, dir: &str) -> Option<Vec<Json>> {
    // A path cigen can name exactly: no `..`, no empty or hidden part.
    let dir = dir.trim_end_matches('/');
    if dir.is_empty()
        || dir
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || dir.chars().any(super::super::text::hidden)
    {
        return None;
    }
    let real_root = root.canonicalize().ok()?;
    let real_dir = root.join(dir).canonicalize().ok()?;
    if !real_dir.starts_with(&real_root) {
        return None;
    }
    let text = ["action.yml", "action.yaml"].iter().find_map(|name| {
        // `safe_file::read` takes only a regular file, never through a link.
        let path = root.join(dir).join(name);
        let bytes = super::super::safe_file::read(&path, super::MAX_BYTES).ok()?;
        String::from_utf8(bytes).ok()
    })?;
    let action: Value = serde_yaml::from_str(&text).ok()?;
    let steps = match action.get("runs").and_then(|runs| runs.get("steps")) {
        Some(Value::Sequence(steps)) => steps,
        // A JavaScript or Docker action has no steps of its own to read.
        _ => return Some(Vec::new()),
    };
    Some(
        steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let facts = super::steps::step_facts(index, step);
                json!({ "action": facts["action"], "with": facts["with"] })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn a_composite_actions_steps_are_read_one_level_deep() {
        let dir = repo(&[(
            ".github/actions/setup/action.yml",
            "runs:\n  using: composite\n  steps:\n    - uses: actions/setup-node@v4\n      with:\n        cache: npm\n    - uses: ./.github/actions/inner\n",
        )]);
        let (steps, unread) = local_actions(
            dir.path(),
            &["./.github/actions/setup", "actions/checkout@v4"],
        );
        assert_eq!(
            steps,
            vec![
                json!({"action": "actions/setup-node", "with": {"cache": "npm"}}),
                json!({"action": "", "with": {}}),
            ]
        );
        assert!(unread.is_empty());
    }

    #[test]
    fn what_cant_be_read_is_named() {
        let dir = repo(&[
            (".github/actions/broken/action.yml", "runs: ["),
            (
                ".github/actions/ok/action.yml",
                "runs:\n  using: composite\n  steps: []\n",
            ),
            (".github/x/README", ""),
        ]);
        // A `..` part names a folder inexactly even inside the repository.
        let uses = [
            "./.github/actions/missing",
            "./.github/actions/broken",
            "./../outside",
            "./.github/x/../actions/ok",
        ];
        let (steps, unread) = local_actions(dir.path(), &uses);
        assert!(steps.is_empty());
        assert_eq!(unread, uses);
    }

    /// A link is never followed, inside the repository or out of it.
    #[cfg(unix)]
    #[test]
    fn a_linked_action_file_is_unread() {
        let outside = repo(&[("action.yml", "runs:\n  using: composite\n  steps: []\n")]);
        let dir = repo(&[]);
        std::fs::create_dir_all(dir.path().join(".github/actions/x")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("action.yml"),
            dir.path().join(".github/actions/x/action.yml"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join(".github/actions/y")).unwrap();
        let (_, unread) =
            local_actions(dir.path(), &["./.github/actions/x", "./.github/actions/y"]);
        assert_eq!(unread, ["./.github/actions/x", "./.github/actions/y"]);
    }
}
