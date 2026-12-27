//! #1100: GitHub refuses a whole workflow over a job id of 100 characters or more, and a matrix
//! instance's id holds every value of its row. cigen shortens such an id the same way everywhere
//! the instance is named, and generate fails on any other id GitHub would refuse.

mod support;

use support::fixture_repo::FixtureRepo;

/// A value that makes `test-<value>` 126 characters long, as in the docs (`jobs.md`).
const LONG: &str = "--no-default-features --features native-tls-vendored-aarch64-linux-android-build --lib \
                    --bins --tests-cross-ubuntu-latest";

/// What `test-<LONG>` is generated as: the docs' example.
const SHORTENED: &str =
    "test---no-default-features_--features_native-tls-vendored-aarch64-linux-an-05f3020044";

fn repo(jobs: &str) -> FixtureRepo {
    repo_with("", jobs)
}

/// A repository whose workflow has the `settings` lines (`skip: planner`) and the `jobs`.
fn repo_with(settings: &str, jobs: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\nworkflows:\n  ci:\n{settings}    jobs:\n{jobs}"),
    )
    .write("src/check.sh", "echo checked\n");
    repo.commit("jobs");
    repo
}

fn generate(repo: &FixtureRepo) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap()
}

/// The generated workflow's jobs, by id.
fn jobs(repo: &FixtureRepo) -> serde_yaml::Mapping {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    workflow["jobs"].as_mapping().unwrap().clone()
}

fn needs(jobs: &serde_yaml::Mapping, id: &str) -> Vec<String> {
    let job = &jobs[id];
    match &job["needs"] {
        serde_yaml::Value::Sequence(list) => list
            .iter()
            .filter_map(|need| need.as_str().map(str::to_string))
            .collect(),
        serde_yaml::Value::String(one) => vec![one.clone()],
        _ => Vec::new(),
    }
}

fn job(name: &str, extra: &str) -> String {
    format!(
        "      {name}:\n        image: ubuntu-latest\n        inputs: ['src/**']\n{extra}        \
         steps:\n          - run: sh src/check.sh\n"
    )
}

#[test]
fn a_long_instance_id_is_shortened_wherever_the_instance_is_named() {
    let matrix = format!("        matrix:\n          args: [{LONG:?}, short]\n");
    let repo = repo(&format!(
        "{}{}{}",
        job("test", &matrix),
        job(
            "pair",
            &format!("{matrix}        needs: ['test-${{{{ matrix.args }}}}']\n")
        ),
        job("report", "        needs: [test]\n"),
    ));
    let output = generate(&repo);
    assert!(output.status.success(), "{output:?}");
    let first = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let jobs = jobs(&repo);

    for id in jobs.keys().filter_map(|key| key.as_str()) {
        assert!(id.len() < 100, "`{id}` is {} characters", id.len());
    }
    let ids: Vec<&str> = jobs.keys().filter_map(|key| key.as_str()).collect();
    assert!(jobs.contains_key(SHORTENED), "{ids:?}");
    assert!(jobs.contains_key("test-short"));
    // A paired need and a need on the whole job both name the shortened id.
    let pair = format!("pair-{}", &SHORTENED["test-".len()..]);
    let pair = jobs
        .keys()
        .filter_map(|key| key.as_str())
        .find(|id| id.starts_with(&pair[..60]))
        .unwrap_or_else(|| panic!("{ids:?}"));
    assert!(
        needs(&jobs, pair).contains(&SHORTENED.to_string()),
        "{:?}",
        needs(&jobs, pair)
    );
    assert!(needs(&jobs, "report").contains(&SHORTENED.to_string()));

    // The same config generates the same ids.
    assert!(generate(&repo).status.success());
    let second = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert_eq!(first, second);
}

#[test]
fn an_entry_named_as_a_shortened_id_is_a_clash_that_names_both() {
    let suffix = &SHORTENED["test-".len()..];
    let repo = repo(&job(
        "test",
        &format!(
            "        matrix:\n          - {{ args: {LONG:?} }}\n          \
             - {{ args: other, job_name_suffix: {suffix} }}\n"
        ),
    ));
    let output = generate(&repo);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(SHORTENED), "{stderr}");
    assert!(
        stderr.contains("args: other") && stderr.contains("args: --no-default"),
        "{stderr}"
    );
}

#[test]
fn an_id_github_would_refuse_that_cigen_does_not_shorten_fails_generate() {
    // An instance id of 99 characters fits, but under the planner its stand-in,
    // `cigen_skipped_<id>`, is a job of its own, and that id doesn't.
    let value = "v".repeat(99 - "test-".len());
    let stand_in = format!(
        "        matrix:\n          target: [{value}]\n        when_skipped:\n          steps:\n            \
         - run: echo skipped\n"
    );
    // A job without a matrix keeps its name, however long.
    let long_name = format!("a{}", "b".repeat(100));
    let planned = || repo_with("    skip: planner\n", &job("test", &stand_in));
    for repo in [planned(), repo(&job(&long_name, ""))] {
        let output = generate(&repo);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains("100 characters or more"), "{stderr}");
    }
    let output = generate(&planned());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!("cigen_skipped_test-{value}")),
        "{stderr}"
    );
}
