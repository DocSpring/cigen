//! cigen's local actions, the skip actions (`.github/cigen/skip-start/action.yml` and
//! `skip-end/action.yml`, #628) and the java module's (`java-restore` and `java-save`), are checked
//! against their digest exactly, so a formatter that rewrites them fails every job that uses them. prettier, which many projects run on every `.yml` in a commit hook (cigen's own
//! lefthook does), must find nothing to change in them, with double or single quotes preferred.

mod support;

use std::path::PathBuf;
use std::process::Command;

/// Each of cigen's local actions, from the first fixture that has it (every fixture's are the
/// same).
fn actions() -> Vec<(String, String)> {
    let root = support::repo_root().join("integration_tests");
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    fixtures.sort();
    ["skip-start", "skip-end", "java-restore", "java-save"]
        .iter()
        .map(|name| {
            let file =
                |fixture: &PathBuf| fixture.join(".github/cigen").join(name).join("action.yml");
            let fixture = (fixtures.iter())
                .find(|fixture| file(fixture).is_file())
                .unwrap_or_else(|| panic!("no fixture has the {name} action"));
            (
                name.to_string(),
                std::fs::read_to_string(file(fixture)).unwrap(),
            )
        })
        .collect()
}

#[test]
fn prettier_leaves_cigens_actions_as_they_are() {
    // The project's prettier (`pnpm install`), or the one `CIGEN_PRETTIER` names, for a copy of
    // the checkout without `node_modules` (`scripts/on-dev` leaves it out).
    let prettier = std::env::var_os("CIGEN_PRETTIER").map_or_else(
        || support::repo_root().join("node_modules/.bin/prettier"),
        |path| support::repo_root().join(path),
    );
    if !prettier.is_file() {
        // CI's test shards have no Node: the `lint` job runs the same check there.
        eprintln!("skipping: no {} (run pnpm install)", prettier.display());
        return;
    }
    // A folder of their own, outside the project, so no ignore file or config of cigen's applies.
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for (name, text) in actions() {
        let file = dir.path().join(format!("{name}.yml"));
        std::fs::write(&file, text).unwrap();
        files.push(file);
    }
    let mut problems = Vec::new();
    for options in [&[][..], &["--single-quote"][..]] {
        let output = Command::new(&prettier)
            .args(["--check", "--no-config", "--no-editorconfig"])
            .args(options)
            .args(&files)
            .current_dir(dir.path())
            .output()
            .unwrap();
        if !output.status.success() {
            problems.push(format!(
                "prettier --check {options:?}:\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
