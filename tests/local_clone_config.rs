//! `local_clone:` in `cigen generate`: what it refuses, that it's in no job's hash, and that a
//! job with it still skips in mockci.

mod support;

use support::fixture_repo::FixtureRepo;

fn refusal(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    repo.try_generate().unwrap_err()
}

const JOB: &str = "workflows:\n  ci:\n    jobs:\n      test:\n        github:\n          runs-on: [self-hosted]\n        steps:\n          - run: make test\n";

#[test]
fn a_local_clone_cigen_cannot_apply_is_refused() {
    for (setting, says) in [
        ("true", "names no folder"),
        ("cache/git", "isn't an absolute path"),
        ("{ path: /srv/git, timeout: 0 }", "would never wait"),
    ] {
        let error = refusal(&format!("provider: github\nlocal_clone: {setting}\n{JOB}"));
        assert!(error.contains(says), "{setting}: {error}");
    }

    let other_ref = JOB.replace(
        "        steps:",
        "        checkout:\n          ref: v1\n        steps:",
    );
    let error = refusal(&format!(
        "provider: github\nlocal_clone: /srv/git\n{other_ref}"
    ));
    assert!(error.contains("checks out another `ref`"), "{error}");
    let off = other_ref.replace(
        "        steps:",
        "        local_clone: false\n        steps:",
    );
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\nlocal_clone: /srv/git\n{off}"),
    );
    assert!(
        repo.try_generate().is_ok(),
        "`local_clone: false` on the job clears it"
    );

    let target = format!(
        "provider: github\nlocal_clone: /srv/git\ngithub:\n  on:\n    pull_request_target: {{}}\n{JOB}"
    );
    let error = refusal(&target);
    assert!(error.contains("pull_request_target"), "{error}");
}

/// The setting changes where the checkout's objects come from, never the commit: generating with
/// it changes no job's hash, and the rest of the job's steps are the same.
#[test]
fn the_local_clone_changes_no_hash() {
    let generate = |top: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\n{top}{}",
                JOB.replace(
                    "        steps:",
                    "        inputs: ['src/**']\n        steps:"
                )
            ),
        )
        .write("src/a.txt", "a\n")
        .generate();
        let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
        let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        let steps: Vec<serde_yaml::Value> = workflow["jobs"]["test"]["steps"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter(|step| {
                !matches!(
                    step["name"].as_str(),
                    Some("Prepare local clone" | "Verify checkout")
                )
            })
            .cloned()
            .collect();
        steps
    };
    assert_eq!(generate(""), generate("local_clone: /srv/git\n"));
}

fn skip_repo(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: {{ name: Run tests, command: cat src/lib.rs }}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo
}

fn job_hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn the_setting_is_in_no_jobs_hash() {
    let plain = skip_repo("");
    let with = skip_repo("local_clone: { path: /srv/git, timeout: 60 }\n");
    assert_eq!(job_hash(&plain), job_hash(&with));
}

/// mockci's runner says `self-hosted`, so both steps run there. The job still skips when nothing
/// it hashes changed, and runs when an input does.
#[test]
fn a_job_with_a_local_clone_still_skips_and_reruns_when_an_input_changes() {
    use support::skip::{WORKFLOW, push, simulator, tests_ran};
    let mirrors = tempfile::tempdir().unwrap();
    let repo = skip_repo(&format!("local_clone: {}\n", mirrors.path().display()));
    repo.generate();
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(first.job("test").ran("Prepare local clone"), "{first}");
    assert!(first.job("test").ran("Verify checkout"), "{first}");
    repo.write("README.md", "docs\n");
    let second = sim.run(WORKFLOW, &push(&repo.commit("docs"))).unwrap();
    assert!(!tests_ran(&second), "{second}");
    repo.write("src/lib.rs", "pub fn two() {}\n");
    let third = sim.run(WORKFLOW, &push(&repo.commit("change"))).unwrap();
    assert!(tests_ran(&third), "{third}");
}

/// Prepare runs only for trusted code: never under `pull_request_target`, and never for any event
/// about a fork's pull request (`pull_request`, `pull_request_review`, …). Verify runs on every
/// self-hosted Linux run, since a workspace keeps its link to the mirror.
#[test]
fn prepare_is_held_to_trusted_runs_and_verify_to_linux() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\nlocal_clone: /srv/git\n{JOB}"),
    )
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let condition = |name: &str| {
        steps
            .iter()
            .find(|step| step["name"].as_str() == Some(name))
            .and_then(|step| step["if"].as_str())
            .unwrap_or_else(|| panic!("no {name} in {text}"))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        condition("Prepare local clone"),
        "runner.environment == 'self-hosted' && runner.os == 'Linux' && github.event_name != \
         'pull_request_target' && (github.event.pull_request == null || \
         github.event.pull_request.head.repo.full_name == github.repository)"
    );
    assert_eq!(
        condition("Verify checkout"),
        "runner.environment == 'self-hosted' && runner.os == 'Linux'"
    );
}

/// Both steps expect skip-worktree entries only in a job whose own checkout is sparse.
#[test]
fn only_a_sparse_checkout_tells_the_steps_to_expect_skipped_files() {
    let env = |job: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!("provider: github\nlocal_clone: /srv/git\n{job}"),
        )
        .generate();
        let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
        let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        let steps = workflow["jobs"]["test"]["steps"]
            .as_sequence()
            .unwrap()
            .clone();
        ["Prepare local clone", "Verify checkout"].map(|name| {
            let step = steps.iter().find(|step| step["name"] == name).unwrap();
            step["env"]["CIGEN_LOCAL_CLONE_SPARSE"]
                .as_str()
                .map(str::to_string)
        })
    };
    assert_eq!(env(JOB), [None, None]);
    let sparse = JOB.replace(
        "        steps:",
        "        checkout:\n          sparse-checkout: src\n        steps:",
    );
    let on = Some("true".to_string());
    assert_eq!(env(&sparse), [on.clone(), on]);
}
