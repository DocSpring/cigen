//! A job under `skip: planner` that runs GitHub's own matrix on more than one OS: its entries
//! share one pass, so the planner can't skip them one by one, and each gets a runner on every
//! push. `cigen generate` and `cigen validate` warn (`mixed_os_matrix` in `--format json`) and
//! suggest a cigen `matrix:`, whose entries the planner skips on their own.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

fn repo(job: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             test:\n{job}        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Test, command: sh src/test.sh, shell: bash }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n");
    repo
}

fn stderr(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

const GITHUB_MATRIX: &str = "        image: ${{ matrix.os }}\n        github:\n          strategy:\n            \
                             matrix:\n              os: [ubuntu-latest, macos-latest, windows-latest]\n";

const WARNING: &str = "warning: job `test` in workflow `ci` runs GitHub's own matrix on Linux, macOS and Windows: its entries share one pass, so the planner can't skip one without the others, and every entry gets a runner on each push. Write it as a cigen `matrix:` instead, which makes each entry a job the planner skips on its own.";

#[test]
fn a_github_matrix_on_several_oses_is_warned_about() {
    let repo = repo(GITHUB_MATRIX);
    let generated = stderr(&repo, &["generate", "--config", ".cigen"]);
    assert!(generated.contains(WARNING), "{generated}");
    let validated = stderr(&repo, &["validate", "--config", ".cigen"]);
    assert!(validated.contains(WARNING), "{validated}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let codes: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|warning| warning["code"].as_str())
        .collect();
    assert!(codes.contains(&"mixed_os_matrix"), "{report}");
}

/// One OS, or a cigen `matrix:` (a job per entry), gets no warning.
#[test]
fn one_os_or_a_cigen_matrix_gets_none() {
    let one_os = "        image: ${{ matrix.os }}\n        github:\n          strategy:\n            \
                  matrix:\n              os: [ubuntu-latest, ubuntu-24.04-arm]\n";
    let cigen_matrix = "        image: ${{ matrix.os }}\n        matrix:\n          \
                        - { os: ubuntu-latest }\n          - { os: windows-latest }\n";
    for job in [one_os, cigen_matrix] {
        let repo = repo(job);
        let generated = stderr(&repo, &["generate", "--config", ".cigen"]);
        assert!(!generated.contains("GitHub's own matrix on"), "{generated}");
    }
}
