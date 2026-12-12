//! A cigen `matrix:` job runs as its instances, each with its entry's values in its steps, so its
//! directories are judged instance by instance, as generating it judges them (#407). An
//! expression the matrix fills (`cargo +${{ matrix.toolchain }} test`) doesn't keep the job from
//! skipping, and a filled `cd` is followed into the directory it lands in. `explain`, `replay`
//! and the generated workflow agree on each. An instance whose own directory cigen can't place,
//! and a directory from a variable, are refused (`strict_inputs`), naming the job and the step.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};
use support::replay_history::{DAY, IMAGE, START};

/// The config, with the jobs whose steps cigen refuses (`mixed`, one of whose instances leaves
/// the project, and `elsewhere`) when `refused` is set.
fn config(refused: bool) -> String {
    let job = |id: &str, extra: &str, run: &str| {
        format!(
            "      {id}:\n        {IMAGE}\n        inputs: ['src/**']\n{extra}        steps:\n          - run: {run}\n"
        )
    };
    let jobs = format!(
        "{}{}",
        job(
            "toolchains",
            "        matrix:\n          toolchain: [stable, beta]\n",
            "cargo +${{ matrix.toolchain }} test"
        ),
        job(
            "dirs",
            "        matrix:\n          dir: [a, b]\n",
            "cd ${{ matrix.dir }} && sh run.sh"
        ),
    );
    let refused_jobs = format!(
        "{}{}",
        // `..` leaves the project: that instance can't be placed, the other can.
        job(
            "mixed",
            "        matrix:\n          dir: [a, '..']\n",
            "cd ${{ matrix.dir }} && sh run.sh"
        ),
        job("elsewhere", "", "cd \"$DIR\" && sh run.sh"),
    );
    let refused_jobs = if refused { refused_jobs } else { String::new() };
    format!("provider: github\nworkflows:\n  ci:\n    jobs:\n{jobs}{refused_jobs}")
}

/// c1 adds everything, c2 changes only `a/run.sh`, c3 only the README.
fn repo(refused: bool) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(refused))
        .write("src/lib.rs", "v1")
        .write("README.md", "v1")
        .write("a/run.sh", "echo a\n")
        .write("b/run.sh", "echo b\n");
    repo.commit_at("c1", START);
    repo.write("a/run.sh", "echo a2\n");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3", START + 2 * DAY);
    repo
}

/// Each job replay knows, with whether it always runs.
fn always_runs(report: &serde_json::Value) -> Vec<(String, bool)> {
    report["jobs"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, totals)| (name.clone(), totals["always_runs"] == true))
        .collect()
}

#[test]
fn each_instance_is_judged_by_its_own_steps() {
    let repo = repo(false);
    let report = report(repo.path(), &["--last", "3"], &[]);
    // The filled expression is a literal argument: each instance skips when nothing changed.
    for name in ["toolchains-stable", "toolchains-beta"] {
        assert_eq!(counts(&report, name), (1, 2), "{name}: {report:#}");
    }
    // A filled `cd` is followed: a change in `a` reruns the instance that lands there, and
    // only it.
    assert_eq!(counts(&report, "dirs-a"), (2, 1), "{report:#}");
    assert_eq!(counts(&report, "dirs-b"), (1, 2), "{report:#}");
    // Nothing here always runs.
    assert!(
        always_runs(&report).iter().all(|(_, always)| !always),
        "{report:#}"
    );
}

#[test]
fn explain_agrees_with_each_instance() {
    let repo = repo(false);
    let explain = |job: &str| {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["explain", job])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    for job in ["toolchains", "dirs"] {
        let text = explain(job);
        assert!(!text.contains("never skips"), "{job}: {text}");
    }
}

/// The generated workflow gives a skip flow (its hash step) to exactly the instances replay lets
/// skip: both go through `orchestrator::job_instances`, so they can't drift apart.
#[test]
fn generating_agrees_with_replay() {
    let repo = repo(false);
    support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .assert()
        .success();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let report = report(repo.path(), &["--last", "3"], &[]);
    for (name, always) in always_runs(&report) {
        let steps = workflow["jobs"][name.as_str()]["steps"]
            .as_sequence()
            .unwrap_or_else(|| panic!("no job `{name}` in:\n{text}"));
        let hashes = steps.iter().any(|step| {
            step["name"].as_str() == Some("Compute source hash")
                || step["uses"].as_str() == Some("./.github/cigen/skip-start")
        });
        assert_eq!(hashes, !always, "{name}");
    }
}

/// `validate` refuses the step of the job whose directory is a variable, and the step of
/// `mixed` one of whose instances can't be placed; the matrix jobs whose instances all skip get
/// nothing.
#[test]
fn validate_names_the_instance_that_can_never_skip() {
    let repo = repo(true);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors: Vec<&str> = (report["errors"].as_array().unwrap().iter())
        .filter(|error| error["code"] == "refused_step")
        .map(|error| error["message"].as_str().unwrap())
        .collect();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(
        errors
            .iter()
            .any(|error| error.starts_with("job `elsewhere` (workflow `ci`), step 0")),
        "{errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| error.starts_with("job `mixed` (workflow `ci`), step 0")),
        "{errors:#?}"
    );
    assert!(
        !report["warnings"].to_string().contains("job_never_skips"),
        "{report}"
    );
}
