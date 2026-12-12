//! cigen's skip actions (`.github/cigen/skip-start` and `skip-end`, #628) are files cigen writes
//! itself, so `strict_inputs` (#626) never reads them as one of the job's steps. A job that uses
//! them generates under `strict_inputs` and under `strict_inputs: false` with no refusal or
//! warning about them, `cigen explain` lists no refusal for them, and what goes into the job's
//! hash is their digest, which `cigen hash --skip-actions` checks and mixes in.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// A `test` job that checks its pass in the job, under `strict` (a value of `strict_inputs`, or
/// none).
fn repo(strict: Option<&str>) -> FixtureRepo {
    let strict = strict.map_or(String::new(), |value| format!("strict_inputs: {value}\n"));
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{strict}workflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n");
    repo.commit("initial");
    repo
}

fn generate(repo: &FixtureRepo) -> Value {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

/// Every error and warning `report` holds that names a skip action or refuses or sets aside a
/// step of `test`.
fn about_the_actions(report: &Value) -> Vec<String> {
    ["errors", "warnings"]
        .iter()
        .flat_map(|key| report[key].as_array().cloned().unwrap_or_default())
        .map(|entry| entry.to_string())
        .filter(|text| {
            text.contains("skip-start")
                || text.contains("skip-end")
                || text.contains(".github/cigen")
                || ((text.contains("refused_step") || text.contains("step_set_aside"))
                    && text.contains("test"))
        })
        .collect()
}

#[test]
fn the_skip_actions_are_never_refused_or_set_aside() {
    for strict in [None, Some("true"), Some("false")] {
        let repo = repo(strict);
        let report = generate(&repo);
        assert_eq!(
            about_the_actions(&report),
            Vec::<String>::new(),
            "{strict:?}: {report:#}"
        );
        let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
        assert!(
            workflow.contains("uses: ./.github/cigen/skip-start\n"),
            "{strict:?}: {workflow}"
        );

        let explained = support::cigen()
            .current_dir(repo.path())
            .args(["explain", "test", "--format", "json"])
            .output()
            .unwrap();
        assert!(explained.status.success(), "{explained:?}");
        let explained: Value = serde_json::from_slice(&explained.stdout).unwrap();
        assert_eq!(explained["skip_actions"], true, "{explained:#}");
        let text = explained.to_string();
        assert!(
            !text.contains("skip-start") && !text.contains("refus"),
            "{explained:#}"
        );
    }
}

/// The job's hash in CI is its hash with the actions' digest mixed in, after the files are
/// checked against the digest the workflow passes.
#[test]
fn the_skip_actions_go_into_the_hash_through_their_digest() {
    let repo = repo(None);
    generate(&repo);
    let read = |path: &str| std::fs::read_to_string(repo.path().join(path)).unwrap();
    let digest = cigen::skip_actions::digest(
        &read(".github/cigen/skip-start/action.yml"),
        &read(".github/cigen/skip-end/action.yml"),
    );
    assert!(read(WORKFLOW).contains(&format!("digest: {digest}\n")));
    let hash = |extra: &[&str]| {
        let output = support::cigen()
            .current_dir(repo.path())
            .env_remove("GITHUB_OUTPUT")
            .args(["hash", "--job", "test"])
            .args(extra)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout.lines().last().unwrap_or_default().to_string()
    };
    let plain = hash(&[]);
    assert_eq!(
        hash(&["--skip-actions", &digest]),
        cigen::skip_actions::mix(&plain, &digest)
    );
}
