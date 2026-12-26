//! Helpers for the GitHub planner's scenarios (`skip: planner`): a fixture repository with
//! three planned jobs, and assertions on what ran.

use super::fixture_repo::FixtureRepo;
use super::skip::WORKFLOW;
use cigen_mockci::{Event, Outcome, RunReport, Simulator};

pub const PLANNED: [&str; 3] = ["build", "test", "docs"];

/// `build` hashes `src/` and `Cargo.toml`; `test` needs `build` and hashes `src/` and `tests/`
/// (and build's hash, as every job that needs one does); `docs` hashes `docs/`.
pub fn fixture() -> FixtureRepo {
    fixture_with("", "")
}

/// The fixture, with `test_extra` added to `test`'s config and `on` as the workflow's triggers.
pub fn fixture_with(test_extra: &str, on: &str) -> FixtureRepo {
    fixture_with_jobs(test_extra, on, "")
}

/// The fixture with `test_extra` and `on`, and `jobs` (config text, indented as a job) added to
/// the workflow.
pub fn fixture_with_jobs(test_extra: &str, on: &str, jobs: &str) -> FixtureRepo {
    fixture_with_top("", test_extra, on, jobs)
}

/// As [`fixture_with_jobs`], with `files` (path, contents) written before it generates: the
/// scripts the added jobs run.
pub fn fixture_with_job_files(
    test_extra: &str,
    on: &str,
    jobs: &str,
    files: &[(&str, &str)],
) -> FixtureRepo {
    fixture_with_top_files("", test_extra, on, jobs, files)
}

/// The fixture, its workflow keeping passes in the HTTP pass store at `url` (`pass_store:`).
pub fn fixture_with_store(url: &str) -> FixtureRepo {
    fixture_with_top(&format!("pass_store:\n  url: {url}\n"), "", "", "")
}

/// The fixture with `top` (top-level config keys) as well.
pub fn fixture_with_top(top: &str, test_extra: &str, on: &str, jobs: &str) -> FixtureRepo {
    fixture_with_top_files(top, test_extra, on, jobs, &[])
}

fn fixture_with_top_files(
    top: &str,
    test_extra: &str,
    on: &str,
    jobs: &str,
    files: &[(&str, &str)],
) -> FixtureRepo {
    let on = if on.is_empty() {
        String::new()
    } else {
        format!("    github:\n      on:\n{on}")
    };
    let repo = FixtureRepo::new();
    write_config(&repo, top, &on, test_extra, jobs);
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.write("src/build.sh", "echo building\n")
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("tests/test.sh", "echo testing\n")
        .write("docs/build.sh", "echo docs\n")
        .generate();
    repo
}

/// The fixture with `settings` (workflow keys, indented under the workflow) in place of `on`.
pub fn fixture_with_settings(settings: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    write_config(&repo, "", settings, "", "");
    repo.write("src/build.sh", "echo building\n")
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("tests/test.sh", "echo testing\n")
        .write("docs/build.sh", "echo docs\n")
        .generate();
    repo
}

/// Writes the fixture's `.cigen/config.yml`, with `settings` as extra workflow keys, and
/// regenerates nothing.
pub fn write_config(repo: &FixtureRepo, top: &str, settings: &str, test_extra: &str, jobs: &str) {
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n{settings}    jobs:\n      \
             build:\n        image: rust:latest\n        inputs: ['src/**', 'Cargo.toml']\n        \
             steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n      \
             test:\n        image: rust:latest\n        needs: [build]\n        \
             inputs: ['src/**', 'tests/**']\n{test_extra}        \
             steps:\n          - run: {{ name: Run tests, command: sh tests/test.sh }}\n      \
             docs:\n        image: rust:latest\n        inputs: ['docs/**']\n        \
             steps:\n          - run: {{ name: Build docs, command: sh docs/build.sh }}\n{jobs}"
        ),
    );
}

/// The planned jobs that did their work. A job the plan skips must have had no runner at all.
pub fn ran(run: &RunReport) -> Vec<&'static str> {
    PLANNED
        .into_iter()
        .filter(|job| {
            let job = run.job(job);
            match job.result {
                Outcome::Success | Outcome::Failure | Outcome::Cancelled => true,
                Outcome::Skipped => {
                    assert!(job.steps.is_empty(), "a skipped job got a runner\n{run}");
                    false
                }
            }
        })
        .collect()
}

/// Asserts the run passed through its gate, and that no job's hash differed from the plan.
pub fn green(run: &RunReport) {
    assert_eq!(run.job("cigen_gate").result, Outcome::Success, "{run}");
    assert_eq!(run.checks().get("cigen_gate"), cigen_mockci::Check::Success);
    no_expect_warning(run);
}

pub fn no_expect_warning(run: &RunReport) {
    for job in run.jobs.values() {
        for step in &job.steps {
            assert!(
                !step.log.contains("cigen hash differs from the plan"),
                "job `{}` hashed differently from the plan\n{run}",
                job.id
            );
        }
    }
}

pub fn run(sim: &mut Simulator, event: &Event) -> RunReport {
    let run = sim.run(WORKFLOW, event).expect("run the workflow");
    assert!(run.triggered, "{run}");
    run
}

/// Changes a file and commits it.
pub fn change(repo: &FixtureRepo, path: &str, contents: &str) -> String {
    repo.write(path, contents);
    repo.commit(&format!("change {path}"))
}

/// Rewrites the generated workflow (and commits it), to break the planner the way a crash, a
/// bug or GitHub would. A plan output in `from` or `to` may name its job
/// (`needs.cigen_plan.outputs.plan_lint`): it's read under the job's key (`plan_0`), as the
/// workflow names it.
pub fn break_planner(repo: &FixtureRepo, from: &str, to: &str) -> String {
    let path = repo.path().join(WORKFLOW);
    let workflow = std::fs::read_to_string(&path).unwrap();
    let (from, to) = (keyed(&workflow, from), keyed(&workflow, to));
    assert_eq!(workflow.matches(&from).count(), 1, "{from}");
    std::fs::write(&path, workflow.replace(&from, &to)).unwrap();
    repo.commit("break the planner")
}

/// `text` with each plan output named after a planned job of `workflow` under the job's key.
fn keyed(workflow: &str, text: &str) -> String {
    let keys = super::planner_steps::plan_keys(workflow);
    regex::Regex::new(r"outputs\.([A-Za-z0-9_-]+)")
        .unwrap()
        .replace_all(text, |captures: &regex::Captures| {
            let name = &captures[1];
            // `<prefix>_<job>`, where the prefix may hold a `_` too (`passed_sha`).
            let keyed = (name.match_indices('_')).find_map(|(at, _)| {
                let job = &name[at + 1..];
                let (key, _) = keys.iter().find(|(_, planned)| *planned == job)?;
                Some(format!("outputs.{}_{key}", &name[..at]))
            });
            keyed.unwrap_or_else(|| captures[0].to_string())
        })
        .into_owned()
}
