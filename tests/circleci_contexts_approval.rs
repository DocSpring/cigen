//! #1131: an approval behind a job whose contexts depend on the pipeline (#1119). An approval has
//! no `jobs:` entry and no hash step, so the plan writes it no `CIGEN_PIPELINE_CONTEXTS` and
//! edits none of its contexts. It still links the hash chain: a job behind the approval hashes
//! the contexts chosen for the job before it. A trusted context isn't hashed, so a job whose
//! contexts with `when:` are all trusted reads no choice, and neither do the jobs behind it.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// `lint` with `contexts` (its `circleci: { context }` entries), then `approve_release` after
/// every job, then `release`, which needs the approval. `release`'s own triggers are `triggers`.
fn config(contexts: &str, triggers: &str) -> String {
    format!(
        "provider: circleci
workflows:
  ci:
    triggers:
      pushes: ['**']
      schedules:
        - {{ name: nightly, cron: '0 3 * * *' }}
    jobs:
      lint:
        image: cimg/base:current
        inputs: ['src/**']
        circleci:
          context: {contexts}
        steps:
          - run:
              name: Lint
              command: 'echo \"signing=${{SIGNING:-none}} audit=${{AUDIT:-none}} chosen=${{CIGEN_PIPELINE_CONTEXTS-unset}}\"'
      approve_release:
        circleci: {{ type: approval }}
        after_all: true{triggers}
      release:
        image: cimg/base:current
        needs: [approve_release]{triggers}
        inputs: ['src/**']
        steps:
          - run:
              name: Release
              command: 'echo \"chosen=${{CIGEN_PIPELINE_CONTEXTS-unset}}\"'
"
    )
}

/// The issue's repro: a trusted context, and the approval and `release` off `main` only.
const REPRO: &str =
    "[{ name: signing, when: { pushes: ['**', '!main'] }, trust: 'never changes the result' }]";
const OFF_MAIN_ONLY: &str = "\n        triggers: { pushes: ['**', '!main'] }";
/// `signing` off `main`, untrusted: hashed.
const SIGNING_OFF_MAIN: &str = "[{ name: signing, when: { pushes: ['**', '!main'] } }]";
/// `signing` off `main`, untrusted, and `audit` on `main`, trusted.
const SIGNING_AND_AUDIT: &str = "[{ name: signing, when: { pushes: ['**', '!main'] } }, \
     { name: audit, when: { pushes: [main] }, trust: 'audit only logs' }]";

fn fixture(contexts: &str, triggers: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(contexts, triggers))
        .write("src/lint.sh", "echo lint\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = support::skip::simulator(repo);
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim.circleci_context("signing", &[("SIGNING", "key")]);
    sim.circleci_context("audit", &[("AUDIT", "yes")]);
    sim.circleci_schedule_name("nightly");
    sim
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

/// Runs the pipeline; the setup job and the gate pass, so the plan didn't fall back.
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

/// The readers `cigen plan --write-contexts` lists for a `feature` push.
fn readers(repo: &FixtureRepo) -> Vec<String> {
    let flags = repo.path().join("t/flags");
    let out = repo.path().join("t/contexts.json");
    for args in [
        vec![
            "flags",
            "--out",
            flags.to_str().unwrap(),
            "--branch",
            "feature",
            "--tag",
            "",
        ],
        vec![
            "plan",
            "--write-contexts",
            out.to_str().unwrap(),
            "--branch",
            "feature",
            "--tag",
            "",
        ],
    ] {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(&args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
    let chosen: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap();
    (chosen["readers"].as_array().unwrap().iter())
        .map(|name| name.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_issues_repro_plans_and_a_trusted_context_has_no_readers() {
    let repo = fixture(REPRO, OFF_MAIN_ONLY);
    let sha = repo.commit("initial");
    assert_eq!(readers(&repo), Vec::<String>::new());
    let mut sim = simulator(&repo);
    let feature = green(&mut sim, &push("feature", &sha));
    assert!(feature.ran("lint") && feature.ran("release"), "{feature}");
    assert!(
        log(&feature, "lint").contains("signing=key audit=none chosen=unset"),
        "{feature}"
    );
    assert!(
        log(&feature, "release").contains("chosen=unset"),
        "{feature}"
    );
}

#[test]
fn an_approval_is_no_reader_and_the_jobs_around_it_are() {
    let repo = fixture(SIGNING_OFF_MAIN, OFF_MAIN_ONLY);
    let sha = repo.commit("initial");
    assert_eq!(readers(&repo), ["lint", "release"]);
    let mut sim = simulator(&repo);
    let feature = green(&mut sim, &push("feature", &sha));
    assert!(feature.ran("release"), "{feature}");
    assert!(
        log(&feature, "release").contains("chosen={\"lint\":[\"signing\"]}"),
        "{feature}"
    );
}

/// `release` waits for the approval, which waits for `lint`: `lint`'s chosen contexts are in
/// `release`'s hash through it, so a pass on `main` without `signing` doesn't skip `release` on a
/// branch with it.
#[test]
fn changing_the_chosen_contexts_reruns_the_job_behind_the_approval() {
    let repo = fixture(SIGNING_OFF_MAIN, "");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    let main = green(&mut sim, &push("main", &sha));
    assert!(main.ran("lint") && main.ran("release"), "{main}");
    let again = green(&mut sim, &push("main", &sha));
    assert!(!again.ran("lint") && !again.ran("release"), "{again}");

    let feature = green(&mut sim, &push("feature", &sha));
    assert!(feature.ran("lint"), "{feature}");
    assert!(
        feature.ran("release"),
        "lint's contexts changed, so the job behind the approval reruns\n{feature}"
    );
    let feature_again = green(&mut sim, &push("feature", &sha));
    assert!(!feature_again.ran("release"), "{feature_again}");
}

/// One job with a trusted and an untrusted context with `when:`: the untrusted one is hashed in
/// each pipeline, the trusted one never, and each is attached only where its `when:` says.
#[test]
fn a_trusted_and_an_untrusted_context_on_one_job() {
    let repo = fixture(SIGNING_AND_AUDIT, "");
    let sha = repo.commit("initial");
    assert_eq!(readers(&repo), ["lint", "release"]);
    let mut sim = simulator(&repo);

    let main = green(&mut sim, &push("main", &sha));
    assert!(
        log(&main, "lint").contains("signing=none audit=yes chosen={\"lint\":[]}"),
        "{main}"
    );
    let feature = green(&mut sim, &push("feature", &sha));
    assert!(
        log(&feature, "lint").contains("signing=key audit=none chosen={\"lint\":[\"signing\"]}"),
        "{feature}"
    );
    assert!(feature.ran("release"), "{feature}");
}

#[test]
fn an_approval_with_a_context_that_has_when_is_refused() {
    let repo = FixtureRepo::new();
    let config = config("[shared]", "").replace(
        "        circleci: { type: approval }",
        "        circleci:\n          type: approval\n          context: [{ name: signing, when: { pushes: [main] } }]",
    );
    repo.write(".cigen/config.yml", &config)
        .write("src/lint.sh", "echo lint\n");
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("approve_release"), "{error}");
    assert!(error.contains("approval"), "{error}");
}
