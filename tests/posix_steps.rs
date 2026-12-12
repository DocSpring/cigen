//! Steps that may run under plain `sh` stay POSIX (#345). On GitHub a run step with no `shell:`
//! runs `sh -e {0}` in a container job, and under `defaults.run.shell: sh` anywhere. On CircleCI
//! a job with `shell: /bin/sh`, or an image with no bash, runs every step with `sh`. The scripts
//! cigen writes under `.github/cigen/` run with `sh`. `/bin/sh` is often a dash without
//! `pipefail` (Debian before 0.5.12-7: bookworm, Ubuntu 22.04 and 24.04), so one bash-only line
//! fails the job before it starts.
//!
//! This reads what `cigen generate` wrote for every fixture: the golden fixtures, which
//! `golden_fixtures` keeps up to date, and this repository's own workflow. It doesn't depend on
//! the machine's `sh`, unlike a mockci run, which uses the host's.

use std::path::{Path, PathBuf};

use regex::Regex;
use serde_yaml::Value;

/// Bash-only syntax, with what it is.
const BASH_ONLY: &[(&str, &str)] = &[
    (r"\bpipefail\b", "set -o pipefail"),
    (r"\[\[", "[[ ]]"),
    (r"<<<", "a here-string"),
    (r"[<>]\(", "process substitution"),
    (r"(?m)^\s*local\s", "local"),
    (
        r"(?m)(^|[;&|]\s*)(source|function|declare|typeset|shopt)\s",
        "a bash builtin",
    ),
    (r"\b[A-Za-z_][A-Za-z0-9_]*=\(", "an array"),
    (r"\$\{[A-Za-z_][A-Za-z0-9_]*\[", "an array"),
    (r"\$'", "$'...' quoting"),
    (r"\[ [^\]\n]* == ", "== in [ ]"),
];

fn bash_only(script: &str) -> Vec<&'static str> {
    BASH_ONLY
        .iter()
        .filter(|(pattern, _)| Regex::new(pattern).unwrap().is_match(script))
        .map(|(_, what)| *what)
        .collect()
}

fn files(root: &Path, keep: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .map(|entry| entry.into_path())
        .filter(|path| path.is_file() && keep(path))
        .collect();
    found.sort();
    found
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn under(path: &Path, dirs: &[&str], extension: &str) -> bool {
    let text = path.to_string_lossy();
    dirs.iter().any(|dir| text.contains(&format!("/{dir}/")))
        && path.extension().is_some_and(|e| e == extension)
}

fn github_workflows() -> Vec<PathBuf> {
    let mut found = files(&repo().join("integration_tests"), &|path| {
        under(path, &[".github/workflows"], "yml")
    });
    found.push(repo().join(".github/workflows/ci.yml"));
    found
}

#[test]
fn a_github_step_with_no_shell_is_posix() {
    let mut problems = Vec::new();
    let mut checked = 0;
    for path in github_workflows() {
        let workflow: Value = serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let Some(jobs) = workflow["jobs"].as_mapping() else {
            continue;
        };
        for (job, body) in jobs {
            for step in body["steps"].as_sequence().into_iter().flatten() {
                let Some(script) = step["run"].as_str() else {
                    continue;
                };
                if step.get("shell").is_some() {
                    continue;
                }
                checked += 1;
                let found = bash_only(script);
                if !found.is_empty() {
                    problems.push(format!(
                        "{} {} {:?}: {found:?}",
                        path.strip_prefix(repo()).unwrap().display(),
                        job.as_str().unwrap_or_default(),
                        step["name"].as_str().unwrap_or_default(),
                    ));
                }
            }
        }
    }
    assert!(checked > 100, "only {checked} steps checked");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn circleci_commands(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Mapping(map) => {
            if let Some(run) = map.get("run") {
                match run {
                    Value::String(command) => out.push(command.clone()),
                    // A step that names bash runs bash, whatever the job's shell.
                    Value::Mapping(_) if run["shell"].as_str() == Some("/bin/bash") => {}
                    Value::Mapping(_) => {
                        if let Some(command) = run["command"].as_str() {
                            out.push(command.to_string());
                        }
                    }
                    _ => {}
                }
            }
            map.values().for_each(|v| circleci_commands(v, out));
        }
        Value::Sequence(items) => items.iter().for_each(|v| circleci_commands(v, out)),
        _ => {}
    }
}

#[test]
fn every_circleci_step_is_posix() {
    let mut problems = Vec::new();
    let mut checked = 0;
    for path in files(&repo().join("integration_tests"), &|path| {
        under(path, &[".circleci"], "yml")
    }) {
        let config: Value = serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut commands = Vec::new();
        circleci_commands(&config, &mut commands);
        for command in commands {
            checked += 1;
            let found = bash_only(&command);
            if !found.is_empty() {
                let first = command.lines().next().unwrap_or_default().to_string();
                problems.push(format!(
                    "{} {first:?}: {found:?}",
                    path.strip_prefix(repo()).unwrap().display()
                ));
            }
        }
    }
    assert!(checked > 100, "only {checked} steps checked");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn cigen_scripts_run_with_sh_are_posix() {
    let mut scripts = files(&repo().join("integration_tests"), &|path| {
        under(path, &[".github/cigen"], "sh")
    });
    scripts.extend(files(&repo().join(".github/cigen"), &|path| {
        path.extension().is_some_and(|e| e == "sh")
    }));
    assert!(scripts.len() > 10, "{scripts:?}");
    let problems: Vec<String> = scripts
        .iter()
        .filter_map(|path| {
            let found = bash_only(&std::fs::read_to_string(path).unwrap());
            (!found.is_empty()).then(|| format!("{}: {found:?}", path.display()))
        })
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The patterns catch what they're for, and leave POSIX alone.
#[test]
fn the_patterns_tell_bash_from_posix() {
    for script in [
        "set -euo pipefail\n",
        "if [[ -n $x ]]; then :; fi\n",
        "read a <<< \"$x\"\n",
        "diff <(a) <(b)\n",
        "f() {\n  local x=1\n}\n",
        "source ./env\n",
        "xs=(a b)\n",
        "echo \"${xs[0]}\"\n",
        "printf $'\\n'\n",
        "[ \"$a\" == b ]\n",
    ] {
        assert!(!bash_only(script).is_empty(), "{script:?}");
    }
    for script in [
        "set -eu\n",
        "x=$(date)\n",
        "n=$(( ${#payload} % 4 ))\n",
        "payload=\"$payload==\"\n",
        "[ \"$a\" = b ] && echo ok\n",
        "cat <<'EOF'\nhi\nEOF\n",
        "echo \"local copy\"\n",
    ] {
        assert!(bash_only(script).is_empty(), "{script:?}");
    }
}
