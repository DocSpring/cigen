//! #284 recheck: a download that names a fixed artifact, with no `if` and no
//! `continue-on-error`, fails when the artifact is missing, so a downloader that passed with it
//! got the artifact and records, even behind a producer it can't read (one it reaches through
//! another job, or a GitHub matrix). Before, it never recorded, so it ran on every push while its
//! producer skipped, and its download failed. And a `failure()` job never makes the jobs it
//! needs run (`decide::running`).

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

const IN_JOB: &str = "        skip: in_job\n";

/// `build` uploads `bin`, under `build_extra` (after its `inputs`).
fn build(skip: &str, build_extra: &str) -> String {
    format!(
        "      build:\n        image: rust:latest\n{skip}        inputs: ['src/**']\n{build_extra}        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n"
    )
}

/// `mid` needs `build` and uploads nothing.
fn mid(skip: &str) -> String {
    format!(
        "      mid:\n        image: rust:latest\n{skip}        needs: [build]\n        inputs: ['mid/**']\n        steps:\n          \
         - run: {{ name: Mid, command: 'cat mid/x' }}\n"
    )
}

/// `report` needs `needs` and downloads `bin` with a plain download.
fn report(skip: &str, needs: &str) -> String {
    format!(
        "      report:\n        image: rust:latest\n{skip}        needs: [{needs}]\n        inputs: ['report/**']\n        steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got }}\n          \
         - run: {{ name: Report, command: 'cat got/bin' }}\n"
    )
}

fn config(planner: bool, jobs: &str) -> String {
    let skip = if planner { "    skip: planner\n" } else { "" };
    format!("provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n{jobs}")
}

fn repo_with(config: &str) -> (FixtureRepo, Simulator) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("mid/x", "mid\n")
        .generate();
    let sim = simulator(&repo);
    (repo, sim)
}

fn green(sim: &mut Simulator, sha: &str) -> RunReport {
    let run = sim.run(WORKFLOW, &push(sha)).expect("run the workflow");
    assert!(run.triggered, "{run}");
    for (name, job) in &run.jobs {
        assert_ne!(job.result, Outcome::Failure, "{name}: {run}");
    }
    run
}

fn reported(run: &RunReport) -> bool {
    let job = run.job("report");
    job.result != Outcome::Skipped && job.ran("Report")
}

/// The first push runs `report`; the same commit and an unrelated one skip it, all green.
fn records(label: &str, config: &str) {
    let (repo, mut sim) = repo_with(config);
    let sha = repo.commit("initial");
    let first = green(&mut sim, &sha);
    assert!(reported(&first), "{label}: {first}");
    let again = green(&mut sim, &sha);
    assert!(!reported(&again), "{label}: {again}");
    repo.write("README.md", "unrelated\n");
    let sha = repo.commit("unrelated");
    let unrelated = green(&mut sim, &sha);
    assert!(!reported(&unrelated), "{label}: {unrelated}");
}

#[test]
fn a_plain_download_behind_a_producer_reached_through_another_job_records() {
    let jobs = |skip: &str| format!("{}{}{}", build(skip, ""), mid(skip), report(skip, "mid"));
    records("default", &config(false, &jobs("")));
    records("planner, all in the job", &config(true, &jobs(IN_JOB)));
    let mixed = format!("{}{}{}", build(IN_JOB, ""), mid(""), report("", "mid"));
    records("planner, in-job producer", &config(true, &mixed));
}

/// mockci can't run a GitHub matrix yet, so this reads the generated workflow: `report`'s record
/// step doesn't wait for `build`'s `cigen_ran`, and the gate records `report`.
#[test]
fn a_plain_download_behind_a_github_matrix_producer_records() {
    let matrix =
        "        github:\n          strategy:\n            matrix:\n              os: [a]\n";
    let jobs = format!("{}{}", build("", matrix), report("", "build"));
    for planner in [false, true] {
        let (repo, _) = repo_with(&config(planner, &jobs));
        let workflow: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
                .unwrap();
        let text = serde_yaml::to_string(&workflow).unwrap();
        assert!(!text.contains("cigen_ran"), "{text}");
        let recorder = if planner { "cigen_gate" } else { "report" };
        let steps = workflow["jobs"][recorder]["steps"].as_sequence().unwrap();
        let record = steps
            .iter()
            .find(|step| {
                step["name"].as_str().is_some_and(|name| {
                    (name.starts_with("Record") || name.starts_with("Save"))
                        && name.contains("report")
                }) || (!planner && step["uses"].as_str() == Some("./.github/cigen/skip-end"))
            })
            .unwrap_or_else(|| panic!("no record step for report: {steps:?}"));
        assert_ne!(record["if"].as_str(), Some("false"), "{record:?}");
    }
}

/// A job the planner always runs (`tail`, no inputs) needs a `failure()` job, which needs
/// `build`: on a green run the `failure()` job never runs, so the plan skips `build` when it
/// passed before.
#[test]
fn a_failure_job_doesnt_make_what_it_needs_run() {
    let jobs = format!(
        "{}      notify:\n        image: rust:latest\n        needs: [build]\n        github:\n          if: failure()\n        steps:\n          \
         - run: {{ name: Notify, command: 'echo failed' }}\n      \
         tail:\n        image: rust:latest\n        needs: [notify]\n        steps:\n          \
         - run: {{ name: Tail, command: 'echo tail' }}\n",
        build("", "")
    );
    let (repo, mut sim) = repo_with(&config(true, &jobs));
    let sha = repo.commit("initial");
    let first = green(&mut sim, &sha);
    assert!(first.job("build").ran("Build"), "{first}");
    repo.write("README.md", "unrelated\n");
    let sha = repo.commit("unrelated");
    let unrelated = green(&mut sim, &sha);
    assert_eq!(
        unrelated.job("build").result,
        Outcome::Skipped,
        "{unrelated}"
    );
}
