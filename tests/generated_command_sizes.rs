//! Every command cigen generates stays well under the limits the CI providers run it under.
//!
//! CircleCI passes a `run` step's command to bash as one argument, and Linux caps one argument
//! at 128 KiB (`MAX_ARG_STRLEN`): a longer one fails with "argument list too long" before the
//! step runs. The setup job's plan once listed every `after` edge as a flag, once for each plan
//! command, and a project with about 150 jobs passed the cap; the graph is now a generated file
//! (`.circleci/graph.yml`). GitHub Actions runs a step's script from a file, but an environment
//! variable is an argument to the process too, and an expression has its own cap (GitHub
//! refuses one over 21,000 characters).
//!
//! The checks run over every fixture's generated files, and over a synthetic project of 160 jobs
//! with 12 `after` jobs each, which generated a 145 KB plan command before.

mod support;

use serde_yaml::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// The most a generated command or environment value may be: well under Linux's 128 KiB.
const COMMAND_LIMIT: usize = 100 * 1024;
/// The most a GitHub expression may be: well under GitHub's 21,000 characters.
const EXPRESSION_LIMIT: usize = 16 * 1024;

/// Each string under `key` anywhere in `value`, with where it is.
fn strings_under<'a>(value: &'a Value, key: &str, at: &str, found: &mut Vec<(String, &'a str)>) {
    match value {
        Value::Mapping(map) => {
            for (name, inner) in map {
                let name = name.as_str().unwrap_or_default();
                let here = format!("{at}.{name}");
                if name == key
                    && let Some(text) = inner.as_str()
                {
                    found.push((here.clone(), text));
                }
                strings_under(inner, key, &here, found);
            }
        }
        Value::Sequence(items) => {
            for (index, inner) in items.iter().enumerate() {
                strings_under(inner, key, &format!("{at}[{index}]"), found);
            }
        }
        _ => {}
    }
}

/// Every string anywhere in `value`, with where it is.
fn every_string<'a>(value: &'a Value, at: &str, found: &mut Vec<(String, &'a str)>) {
    match value {
        Value::Mapping(map) => {
            for (name, inner) in map {
                let name = name.as_str().unwrap_or_default();
                every_string(inner, &format!("{at}.{name}"), found);
            }
        }
        Value::Sequence(items) => {
            for (index, inner) in items.iter().enumerate() {
                every_string(inner, &format!("{at}[{index}]"), found);
            }
        }
        Value::String(text) => found.push((at.to_string(), text)),
        _ => {}
    }
}

/// The problems in the CircleCI config `file`: each `command` over the limit.
fn circleci_problems(file: &Path) -> Vec<String> {
    let value: Value = serde_yaml::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let mut found = Vec::new();
    strings_under(&value, "command", "", &mut found);
    (found.into_iter())
        .filter(|(_, text)| text.len() > COMMAND_LIMIT)
        .map(|(at, text)| format!("{}{at}: a {}-byte command", file.display(), text.len()))
        .collect()
}

/// The problems in the GitHub workflow `file`: each environment value or step script over the
/// command limit, and each expression over the expression limit.
fn github_problems(file: &Path) -> Vec<String> {
    let value: Value = serde_yaml::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let mut problems = Vec::new();
    let mut found = Vec::new();
    every_string(&value, "", &mut found);
    for (at, text) in found {
        if (at.contains(".env.") || at.ends_with(".run")) && text.len() > COMMAND_LIMIT {
            problems.push(format!("{}{at}: {} bytes", file.display(), text.len()));
        }
        for expression in text.split("${{").skip(1) {
            let expression = expression
                .split_once("}}")
                .map_or(expression, |(inside, _)| inside);
            if expression.len() > EXPRESSION_LIMIT {
                problems.push(format!(
                    "{}{at}: a {}-character expression",
                    file.display(),
                    expression.len()
                ));
            }
        }
    }
    problems
}

/// The problems in every generated CircleCI config and GitHub workflow under `root`.
fn problems_under(root: &Path) -> (Vec<String>, usize) {
    let mut problems = Vec::new();
    let mut files = 0;
    for (dir, check) in [
        (".circleci", circleci_problems as fn(&Path) -> Vec<String>),
        (".github/workflows", github_problems),
    ] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let yaml = path
                .extension()
                .is_some_and(|ext| ext == "yml" || ext == "yaml");
            if yaml {
                files += 1;
                problems.extend(check(&path));
            }
        }
    }
    (problems, files)
}

#[test]
fn every_fixtures_commands_stay_under_the_limits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("integration_tests");
    let mut problems = Vec::new();
    let mut files = 0;
    for fixture in std::fs::read_dir(&root).unwrap() {
        let (found, read) = problems_under(&fixture.unwrap().path());
        problems.extend(found);
        files += read;
    }
    assert!(files > 20, "read only {files} generated files");
    assert!(problems.is_empty(), "{problems:#?}");
}

/// A project of 160 jobs, each `after` the 12 before it, on `provider`.
fn large_project(provider: &str) -> FixtureRepo {
    let name = |index: usize| format!("a-job-with-a-rather-long-name-{index:03}");
    let image = match provider {
        "circleci" => "cimg/base:current",
        _ => "ubuntu-latest",
    };
    let mut config = format!("provider: {provider}\nworkflows:\n  ci:\n    jobs:\n");
    for index in 0..160_usize {
        let after: Vec<String> = (index.saturating_sub(12)..index).map(name).collect();
        config.push_str(&format!(
            "      {}:\n        image: {image}\n        inputs: ['src/{index}/**']\n",
            name(index)
        ));
        if !after.is_empty() {
            config.push_str(&format!("        after: [{}]\n", after.join(", ")));
        }
        config.push_str(&format!("        steps:\n          - run: echo {index}\n"));
    }
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config)
        .write("src/0/a.txt", "a\n")
        .generate();
    repo
}

#[test]
fn a_large_circleci_project_plans_from_a_graph_file() {
    let repo = large_project("circleci");
    let (problems, files) = problems_under(repo.path());
    assert!(files >= 2, "{files}");
    assert!(problems.is_empty(), "{problems:#?}");
    // The graph is in its file, written once, and each plan command names it.
    let graph = std::fs::read_to_string(repo.path().join(".circleci/graph.yml")).unwrap();
    assert_eq!(graph.matches("\n- a-job-with").count(), 1_842, "{graph}");
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert!(!setup.contains("--after"), "{setup}");
    assert!(
        setup.contains("--graph .circleci/graph.yml --graph-sha256 "),
        "{setup}"
    );
}

#[test]
fn a_large_github_project_stays_under_the_limits() {
    let repo = large_project("github");
    let (problems, files) = problems_under(repo.path());
    assert!(files >= 1, "{files}");
    assert!(problems.is_empty(), "{problems:#?}");
}
