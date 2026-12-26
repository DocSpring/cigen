//! #949: `validate` warns about a job without `inputs` in a workflow where other jobs have them,
//! since it runs on every commit while the jobs around it skip. `skip: false` says the job runs
//! every time on purpose, and silences the warning.

mod support;

use support::fixture_repo::FixtureRepo;

const CODE: &str = "job_without_inputs";

/// A repository whose `ci` workflow is `jobs` (YAML under `jobs:`), with any `extra` top-level
/// YAML after it.
fn repo(provider: &str, jobs: &str, extra: &str) -> FixtureRepo {
    // `job` writes a GitHub runner image; CircleCI runs a container image.
    let jobs = if provider == "circleci" {
        jobs.replace("ubuntu-latest", "cimg/base:current")
    } else {
        jobs.to_string()
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: {provider}\n{extra}workflows:\n  ci:\n    jobs:\n{jobs}"),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

/// A job named `name` with `keys` (YAML under the job, ending in a newline) and one step.
fn job(name: &str, keys: &str) -> String {
    format!(
        "      {name}:\n        image: ubuntu-latest\n{keys}        steps:\n          - run: echo {name}\n"
    )
}

const INPUTS: &str = "        inputs: ['src/**']\n";

/// `validate --format json`'s report for `repo`, and whether validate passed.
fn validate(repo: &FixtureRepo) -> (serde_json::Value, bool) {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (report, output.status.success())
}

/// The messages of `validate`'s `job_without_inputs` warnings for `repo`.
fn warnings(repo: &FixtureRepo) -> Vec<String> {
    let (report, _) = validate(repo);
    (report["warnings"].as_array().into_iter().flatten())
        .filter(|warning| warning["code"] == CODE)
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_job_without_inputs_beside_jobs_with_them_is_named_with_both_fixes() {
    let jobs = [job("build", INPUTS), job("lint", INPUTS), job("notify", "")].concat();
    let repo = repo("github", &jobs, "");
    let warnings = warnings(&repo);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    for part in [
        "job `notify` has no `inputs`, so it runs on every commit",
        "the other 2 jobs in workflow `ci` skip when their inputs haven't changed",
        "give it `inputs`",
        "`skip: false`",
    ] {
        assert!(warnings[0].contains(part), "{part}\n{}", warnings[0]);
    }
}

#[test]
fn skip_false_says_it_runs_every_time_on_purpose() {
    let jobs = [job("build", INPUTS), job("notify", "        skip: false\n")].concat();
    let repo = repo("github", &jobs, "");
    let (report, passed) = validate(&repo);
    assert!(passed, "{report:#}");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}

#[test]
fn skip_false_changes_nothing_that_is_generated() {
    let plain = [job("build", INPUTS), job("notify", "")].concat();
    let opted = [job("build", INPUTS), job("notify", "        skip: false\n")].concat();
    for provider in ["github", "circleci"] {
        let generated = |jobs: &str| {
            let repo = repo(provider, jobs, "");
            repo.generate();
            let dir = if provider == "github" {
                ".github/workflows"
            } else {
                ".circleci"
            };
            let mut files = Vec::new();
            for entry in std::fs::read_dir(repo.path().join(dir)).unwrap() {
                let path = entry.unwrap().path();
                files.push((
                    path.file_name().unwrap().to_string_lossy().to_string(),
                    std::fs::read_to_string(&path).unwrap(),
                ));
            }
            files.sort();
            files
        };
        assert_eq!(generated(&plain), generated(&opted), "{provider}");
    }
}

#[test]
fn a_template_can_say_skip_false() {
    let jobs = [
        job("build", INPUTS),
        job("notify", "        extends: notifier\n"),
    ]
    .concat();
    let repo = repo(
        "github",
        &jobs,
        "templates:\n  notifier:\n    skip: false\n",
    );
    let (report, passed) = validate(&repo);
    assert!(passed, "{report:#}");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}

#[test]
fn skip_false_on_a_job_with_inputs_is_refused() {
    let jobs = [
        job("build", INPUTS),
        job(
            "deploy",
            "        skip: false\n        inputs: ['src/**']\n",
        ),
    ]
    .concat();
    let repo = repo("github", &jobs, "");
    let (report, passed) = validate(&repo);
    assert!(!passed, "{report:#}");
    let text = report.to_string();
    assert!(
        text.contains("job `deploy` has `inputs`, so `skip: false` can't apply"),
        "{report:#}"
    );
    assert!(text.contains("always_run: true"), "{report:#}");
}

#[test]
fn a_workflow_where_no_job_has_inputs_gets_no_warning() {
    let jobs = [job("build", ""), job("notify", "")].concat();
    let repo = repo("github", &jobs, "");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}

#[test]
fn inputs_in_another_workflow_dont_count() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n{}  release:\n    jobs:\n{}",
            job("build", INPUTS),
            job("publish", "")
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}

#[test]
fn a_job_that_reports_on_the_run_gets_no_warning() {
    // It waits whatever their result, so it can't have `inputs`.
    let jobs = [
        job("build", INPUTS),
        job("report", "        after_all: finished\n"),
    ]
    .concat();
    let repo = repo("github", &jobs, "");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}

#[test]
fn a_circleci_approval_job_gets_no_warning() {
    let jobs = format!(
        "{}      hold:\n        circleci:\n          type: approval\n        needs: [build]\n{}",
        job("build", INPUTS),
        job(
            "deploy",
            "        needs: [hold]\n        inputs: ['src/**']\n"
        )
    );
    let repo = repo("circleci", &jobs, "");
    let warnings = warnings(&repo);
    assert_eq!(warnings, Vec::<String>::new());
}

#[test]
fn one_other_job_is_named_in_the_singular() {
    let jobs = [job("build", INPUTS), job("notify", "")].concat();
    let repo = repo("circleci", &jobs, "");
    let warnings = warnings(&repo);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(
        warnings[0].contains(
            "the other job in workflow `ci`, `build`, skips when its inputs haven't changed"
        ),
        "{}",
        warnings[0]
    );
}

#[test]
fn the_cigen_install_job_gets_no_warning() {
    // It builds the cigen the other jobs run, so it can't skip with it.
    let jobs = [job("build", ""), job("test", INPUTS)].concat();
    let repo = repo("github", &jobs, "cigen_install:\n  job: build\n");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}

#[test]
fn a_job_with_always_run_doesnt_count_as_one_that_skips() {
    let jobs = [
        job(
            "smoke",
            "        always_run: true\n        inputs: ['src/**']\n",
        ),
        job("notify", ""),
    ]
    .concat();
    let repo = repo("github", &jobs, "");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}
