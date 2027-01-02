//! #1119: a CircleCI job's context can depend on the kind of pipeline. An entry of
//! `circleci: { context }` with `when:` (the keys of a job's `triggers:`) is attached only in the
//! pipelines it names. The setup job's plan removes the others from the job's one workflow entry,
//! and writes the contexts it chose into the job's own `environment` (`CIGEN_PIPELINE_CONTEXTS`),
//! which the job's hash step reads. So a pass recorded with a context never skips the job in a
//! pipeline without it, unless the entry says `trust:`.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// `lint` always has `shared`, and `signing` on `pushes` and `tags` names `when:` takes. `after`
/// needs it.
fn config(signing: &str) -> String {
    format!(
        "provider: circleci
workflows:
  ci:
    triggers:
      pushes: ['**']
      tags: ['v*']
      manual: true
      schedules:
        - {{ name: nightly, cron: '0 3 * * *' }}
    jobs:
      lint:
        image: cimg/base:current
        inputs: ['src/**']
        circleci:
          context:
            - shared
            - {signing}
        steps:
          - run:
              name: Lint
              command: 'echo \"shared=${{SHARED:-none}} signing=${{SIGNING:-none}} chosen=${{CIGEN_PIPELINE_CONTEXTS-unset}}\"'
      after:
        image: cimg/base:current
        needs: [lint]
        inputs: ['src/**']
        steps:
          - run: {{ name: After, command: echo after }}
"
    )
}

const ON_MAIN: &str = "{ name: signing, when: { pushes: [main] } }";
const OFF_MAIN: &str = "{ name: signing, when: { pushes: ['**', '!main'] } }";
const TRUSTED_ON_MAIN: &str =
    "{ name: signing, when: { pushes: [main] }, trust: 'signing only adds a signature' }";

fn fixture(signing: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(signing))
        .write("src/lint.sh", "echo lint\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = support::skip::simulator(repo);
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim.circleci_context("shared", &[("SHARED", "yes")]);
    sim.circleci_context("signing", &[("SIGNING", "key")]);
    sim.circleci_schedule_name("nightly");
    sim
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

/// Runs the pipeline; the setup job and the gate pass.
fn green(sim: &mut Simulator, event: &Event) -> PipelineReport {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

fn log(report: &PipelineReport, job: &str) -> String {
    (report.job(job).steps.iter())
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn the_entry_takes_a_context_only_in_the_pipelines_its_when_names() {
    let repo = fixture(OFF_MAIN);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    let feature = green(&mut sim, &push("feature", &sha));
    assert!(
        log(&feature, "lint").contains("shared=yes signing=key chosen={\"lint\":[\"signing\"]}"),
        "{feature}"
    );
    repo.switch("main", false);
    let main = green(&mut sim, &push("main", &sha));
    assert!(
        log(&main, "lint").contains("shared=yes signing=none chosen={\"lint\":[]}"),
        "{main}"
    );
}

/// A pass recorded with the context, on `main`, never skips the job on a branch without it,
/// though branches reuse `main`'s passes; and the job's pass without it doesn't skip it on `main`.
#[test]
fn a_pass_with_a_context_doesnt_skip_the_job_without_it() {
    let repo = fixture(ON_MAIN);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    let main = green(&mut sim, &push("main", &sha));
    assert!(main.ran("lint"), "{main}");
    assert!(log(&main, "lint").contains("signing=key"), "{main}");
    let again = green(&mut sim, &push("main", &sha));
    assert!(!again.ran("lint"), "main skips on its own pass\n{again}");

    let feature = green(&mut sim, &push("feature", &sha));
    assert!(
        feature.ran("lint"),
        "main's pass had the context, so the branch runs the job\n{feature}"
    );
    assert!(log(&feature, "lint").contains("signing=none"), "{feature}");
    // `after` needs `lint`, whose hash changed with its contexts.
    assert!(feature.ran("after"), "{feature}");
    let feature_again = green(&mut sim, &push("feature", &sha));
    assert!(!feature_again.ran("lint"), "{feature_again}");
}

/// A trusted context is left out of the hash: the branch reuses `main`'s pass. A job whose
/// contexts with `when:` are all trusted reads no choice, so the plan writes it no list (#1131).
#[test]
fn a_trusted_context_shares_passes_across_pipelines() {
    let repo = fixture(TRUSTED_ON_MAIN);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    let main = green(&mut sim, &push("main", &sha));
    assert!(
        log(&main, "lint").contains("signing=key chosen=unset"),
        "{main}"
    );
    let feature = green(&mut sim, &push("feature", &sha));
    assert!(!feature.ran("lint"), "{feature}");
    assert!(!feature.ran("after"), "{feature}");
}

/// The list the job hashes (`CIGEN_PIPELINE_CONTEXTS`) is the entry's contexts without the plain
/// and trusted ones, on each kind of pipeline.
#[test]
fn the_hashed_list_is_the_entrys_chosen_contexts() {
    let when = "{ name: signing, when: { tags: ['v*'], manual: true, schedules: [nightly] } }";
    let repo = fixture(when);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    for (event, signed) in [
        (push("main", &sha), false),
        (
            Event::TagPush {
                tag: "v1".into(),
                sha: sha.clone(),
            },
            true,
        ),
        (
            Event::OnBranch {
                name: "schedule".into(),
                branch: "main".into(),
                sha: sha.clone(),
            },
            true,
        ),
    ] {
        let report = green(&mut sim, &event);
        let (signing, chosen) = match signed {
            true => ("key", "[\"signing\"]"),
            false => ("none", "[]"),
        };
        assert!(
            log(&report, "lint")
                .contains(&format!("signing={signing} chosen={{\"lint\":{chosen}}}")),
            "{event:?}\n{report}"
        );
    }
    // A new commit: the tag pipeline's pass, with the same contexts, would skip the job.
    repo.write("src/lint.sh", "echo lint again\n");
    let changed = repo.commit("change");
    let manual = sim
        .run_circleci_with(
            &push("main", &changed),
            serde_json::Map::from_iter([("run_ci".to_string(), serde_json::Value::Bool(true))]),
        )
        .expect("run the pipeline");
    assert!(
        log(&manual, "lint").contains("signing=key chosen={\"lint\":[\"signing\"]}"),
        "{manual}"
    );
}

/// The planned config has one `lint` entry, which the gate and `after` wait for.
#[test]
fn the_job_keeps_one_entry_and_one_name() {
    let repo = fixture(OFF_MAIN);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let report = green(&mut sim, &push("feature", &sha));
    let names: Vec<&str> = report.workflows["ci"]
        .jobs
        .keys()
        .map(String::as_str)
        .filter(|name| name.starts_with("lint"))
        .collect();
    assert_eq!(names, ["lint"], "{report}");
}

/// When the setup job can't tell the pipeline (`cigen flags` fails), the job never runs without
/// its context: it and the jobs that need it are left out, and the setup job fails, naming them.
#[test]
fn unread_flags_leave_the_job_out_and_fail() {
    let repo = fixture(OFF_MAIN);
    let mut sim = simulator(&repo);
    sim.runner_env(
        "BASH_FUNC_cigen%%",
        "() { if [ \"$1\" = flags ]; then echo 'cigen flags broke' >&2; return 1; fi; command cigen \"$@\"; }",
    );
    let sha = repo.commit("initial");
    let report = sim
        .run_circleci(&push("feature", &sha))
        .expect("run the pipeline");
    assert!(!report.ran("lint"), "{report}");
    assert!(!report.ran("after"), "{report}");
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    let setup = log(&report, "setup");
    assert!(setup.contains("the pipeline's contexts"), "{setup}");
    assert!(setup.contains("lint"), "{setup}");
}

/// A cigen config can't set the variable the plan writes.
#[test]
fn a_config_that_sets_the_variable_is_refused() {
    let repo = FixtureRepo::new();
    let config = config(OFF_MAIN).replace(
        "        inputs: ['src/**']\n        circleci:",
        "        inputs: ['src/**']\n        env:\n          CIGEN_PIPELINE_CONTEXTS: x\n        circleci:",
    );
    repo.write(".cigen/config.yml", &config)
        .write("src/lint.sh", "echo lint\n");
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("CIGEN_PIPELINE_CONTEXTS"), "{error}");
}
