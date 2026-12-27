//! #1096: a `jq` program can load a module file (`import "m" as m;`, `include "m";`) from a library
//! path, and cigen doesn't follow the load, so the module wasn't hashed and editing it left the job
//! skipping. A library path or a load in the step is now refused, and a program file given with
//! `-f` that loads a module makes the job always run.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// Whatever refuses it, the job always runs.
const RUNS: &str = "this hash is used once";

fn repo(first: &str) -> FixtureRepo {
    repo_step(&format!("run: {first:?}"))
}

/// A repository whose job's first step is the YAML mapping `step`.
fn repo_step(step: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - {step}\n          \
             - run: {{ name: Run tests, command: sh src/check.sh }}\n"
        ),
    )
    .write("src/check.sh", "echo checked\n")
    .write("data.json", "{\"x\": 1}\n")
    .write("lib/versions.jq", "def latest: .x;\n")
    .write("ci/plain.jq", ".x\n")
    .write("ci/imports.jq", "import \"versions\" as v;\nv::latest\n");
    repo.commit("a job");
    repo
}

fn validated(first: &str) -> std::process::Output {
    validated_in(&repo(first))
}

fn validated_in(repo: &FixtureRepo) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap()
}

fn explained(first: &str) -> String {
    let repo = repo(first);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_library_path_or_a_load_is_refused() {
    for first in [
        "jq -L lib 'import \"versions\" as v; v::latest' data.json",
        "jq 'include \"versions\"; latest' data.json",
        "jq --library-path=lib '.x' data.json",
        "jq -nL lib '.x'",
        "jq -rf ci/imports.jq data.json",
        "jq -n '\"versions\" | modulemeta'",
    ] {
        let output = validated(first);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{first}: {stderr}");
        assert!(stderr.contains("may load a module"), "{first}: {stderr}");
    }
}

#[test]
fn a_program_cigen_cant_read_is_refused() {
    let set_in_the_step =
        repo("PROG='import \"versions\" as v; v::latest'; jq \"$PROG\" data.json");
    let set_in_env = repo_step(
        "{ run: 'jq \"$PROG\" data.json', env: { PROG: 'include \"versions\"; latest' } }",
    );
    for repo in [set_in_the_step, set_in_env] {
        let output = validated_in(&repo);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains("may load a module"), "{stderr}");
    }
    // A file cigen can't see is an input, not the program. Main refuses it as a value that may
    // name a script; this check doesn't add a module refusal of its own.
    let output = validated("jq -r .x \"$GITHUB_EVENT_PATH\"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("may load a module"), "{stderr}");
}

#[test]
fn a_program_file_that_loads_a_module_always_runs() {
    // Under `-f`, the program file is the first positional argument, past any other option.
    for first in [
        "jq -f ci/imports.jq data.json",
        "jq -f -r ci/imports.jq data.json",
        "jq --from-file --arg n 1 ci/imports.jq data.json",
    ] {
        let explained = explained(first);
        assert!(explained.contains(RUNS), "{first}: {explained}");
        assert!(
            explained.contains("may load a module"),
            "{first}: {explained}"
        );
    }
}

#[test]
fn a_plain_program_is_still_accepted() {
    for first in ["jq '.x' data.json", "jq -f ci/plain.jq data.json"] {
        let output = validated(first);
        assert!(output.status.success(), "{first}: {output:?}");
        let explained = explained(first);
        assert!(!explained.contains(RUNS), "{first}: {explained}");
    }
}

#[test]
fn editing_a_plain_program_file_reruns_the_job() {
    let repo = repo("jq -f ci/plain.jq data.json");
    repo.generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("generate");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(!tests_ran(&again), "the job must skip\n{again}");

    repo.write("ci/plain.jq", ".x + 1\n");
    let changed = repo.commit("change the program");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "editing the jq program must rerun the job\n{run}"
    );
}
