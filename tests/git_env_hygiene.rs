//! Every git command cigen or its tests start drops the variables that point git at a particular
//! repository. Inside a commit hook git sets `GIT_DIR` and `GIT_INDEX_FILE`, and a test that ran a
//! bare `git init` or `git config` there once rewrote the repository's own config (bare, and a
//! test identity) and committed into the branch being committed to. Use `cigen::git::command`,
//! or clear the environment beside each `Command::new("git")`.
//!
//! The check is per call site: a file with one cleared spawn and one bare one fails. A spawn
//! passes when `env_remove` or `env_clear` follows it within a few lines, or when it's built
//! inside `isolated(...)` and the file's `fn isolated` calls `env_clear`.

use std::path::Path;

const SPAWN: &str = "Command::new(\"git\")";
/// How many lines after the spawn may clear its environment.
const WINDOW: usize = 8;

/// The 1-based line numbers of the spawns in `text` that leave git's environment as it is.
fn bare_spawns(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let isolated_clears = text
        .split("fn isolated(")
        .nth(1)
        .and_then(|body| body.split("\n}").next())
        .is_some_and(|body| body.contains("env_clear"));
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(SPAWN))
        .filter(|(index, line)| {
            let wrapped = isolated_clears && line.contains(&format!("isolated(&mut {SPAWN}"));
            let cleared = lines[*index..lines.len().min(index + WINDOW + 1)]
                .iter()
                .any(|line| line.contains("env_remove") || line.contains("env_clear"));
            !wrapped && !cleared
        })
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn every_git_command_drops_the_hooks_repository_variables() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut bare = Vec::new();
    for dir in ["src", "tests", "crates", "plugins"] {
        for entry in walkdir::WalkDir::new(root.join(dir)) {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs")
                || path.ends_with("git_env_hygiene.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(path).unwrap();
            for line in bare_spawns(&text) {
                bare.push(format!(
                    "{}:{line}",
                    path.strip_prefix(root).unwrap().display()
                ));
            }
        }
    }
    assert!(
        bare.is_empty(),
        "these start git without clearing GIT_DIR: {bare:?}"
    );
}

#[test]
fn a_bare_spawn_beside_a_cleared_one_is_caught() {
    let text = "fn a() {\n    let mut c = Command::new(\"git\");\n    c.env_remove(\"GIT_DIR\");\n}\n\
        fn b() {\n    let c = Command::new(\"git\");\n    c.arg(\"init\");\n}\n";
    let gap = "\n".repeat(WINDOW);
    assert_eq!(
        bare_spawns(&text.replace("fn b", &format!("{gap}fn b"))),
        [6 + WINDOW]
    );
    // The other way round: a clear further down doesn't cover a spawn above it.
    let (a, b) = text.split_at(text.find("fn b").unwrap());
    assert_eq!(bare_spawns(&format!("{b}{gap}{a}")), [2]);
}

#[test]
fn isolated_counts_only_when_it_clears_the_environment() {
    let spawn = "fn t() {\n    isolated(&mut Command::new(\"git\")).arg(\"init\");\n}\n";
    let clears = "fn isolated(c: &mut Command) -> &mut Command {\n    c.env_clear();\n    c\n}\n";
    let keeps = "fn isolated(c: &mut Command) -> &mut Command {\n    c\n}\n";
    let gap = "\n".repeat(WINDOW);
    assert!(bare_spawns(&format!("{clears}{gap}{spawn}")).is_empty());
    assert_eq!(bare_spawns(&format!("{keeps}{gap}{spawn}")).len(), 1);
}
