//! A job's `triggers:` on CircleCI (#827), end to end in mockci: the job runs only in the
//! pipelines of its workflow they name. The setup job leaves it out of every other one, as it
//! leaves out a job whose commit flag isn't set, so it records no pass and the gate doesn't wait
//! for it. A job that needs a limited one must be left out of the same pipelines or more.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// Tests on every branch and in the nightly schedule. A preview deploy on feature branches only,
/// and a report in the nightly schedule only.
const CONFIG: &str = "provider: circleci
workflows:
  ci:
    triggers:
      pushes: ['**']
      schedules:
        - { name: nightly, cron: '0 3 * * *' }
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: sh src/build.sh }
      deploy_preview:
        image: cimg/base:current
        needs: [build]
        triggers:
          pushes: ['**', '!main']
        inputs: ['src/**']
        steps:
          - run: { name: Deploy, command: echo deploy }
      flaky_report:
        image: cimg/base:current
        triggers:
          schedules: [nightly]
        inputs: ['src/**']
        steps:
          - run: { name: Report, command: echo report }
";

fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo build\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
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

fn setup_log(report: &PipelineReport) -> String {
    report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn a_job_runs_only_in_the_pipelines_its_triggers_name() {
    let repo = fixture(CONFIG);
    let mut sim = simulator(&repo);
    let sha = repo.commit("Add the preview");

    let feature = green(&mut sim, &push("fix/typo", &sha));
    assert!(
        feature.ran("build") && feature.ran("deploy_preview"),
        "{feature}"
    );
    assert!(!feature.ran("flaky_report"), "{feature}");

    let main = green(&mut sim, &push("main", &sha));
    assert!(main.ran("build"), "{main}");
    assert!(
        !main.ran("deploy_preview") && !main.ran("flaky_report"),
        "{main}"
    );
    assert!(
        setup_log(&main).contains(
            "leaving out deploy_preview, flaky_report (their `triggers:` don't name this pipeline)"
        ),
        "{main}"
    );

    let nightly = green(&mut sim, &schedule(&sha));
    assert!(
        nightly.ran("build") && nightly.ran("flaky_report"),
        "{nightly}"
    );
    assert!(!nightly.ran("deploy_preview"), "{nightly}");
}

/// Left out isn't skipped: a pipeline without the job records no pass for it, so the next
/// pipeline that takes it runs it.
#[test]
fn a_left_out_job_records_no_pass() {
    let repo = fixture(CONFIG);
    let mut sim = simulator(&repo);
    let sha = repo.commit("Add the preview");
    green(&mut sim, &push("main", &sha));
    let feature = green(&mut sim, &push("fix/typo", &sha));
    assert!(feature.ran("deploy_preview"), "{feature}");
}

/// A failing job a pipeline leaves out can't fail it, and one it takes does.
#[test]
fn the_gate_waits_only_for_the_jobs_the_pipeline_takes() {
    let config = CONFIG.replace("command: echo deploy", "command: exit 1");
    let repo = fixture(&config);
    let mut sim = simulator(&repo);
    let sha = repo.commit("Break the preview");
    green(&mut sim, &push("main", &sha));
    green(&mut sim, &schedule(&sha));
    let feature = sim
        .run_circleci(&push("fix/typo", &sha))
        .expect("run the pipeline");
    assert_eq!(
        feature.job("deploy_preview").result,
        Outcome::Failure,
        "{feature}"
    );
    assert_ne!(
        feature.job("cigen_gate").result,
        Outcome::Success,
        "{feature}"
    );
}

fn error(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    repo.try_generate().unwrap_err()
}

/// A job that needs a limited job and is left in pipelines it's left out of would wait for a
/// job that never runs: refused, naming both jobs and the pipeline.
#[test]
fn a_dependent_left_in_is_refused() {
    let left_in = CONFIG.replace(
        "      flaky_report:",
        "      smoke_test:\n        image: cimg/base:current\n        needs: [deploy_preview]\n        steps: [{ run: echo smoke }]\n      flaky_report:",
    );
    let error = error(&left_in);
    assert!(
        error.contains("job `smoke_test` needs `deploy_preview`, which is left out of every pipeline but pushes ['**', '!main'], but `smoke_test` isn't"),
        "{error}"
    );

    let scheduled = CONFIG.replace(
        "      flaky_report:",
        "      smoke_test:\n        image: cimg/base:current\n        needs: [deploy_preview]\n        triggers: { pushes: ['**', '!main'], schedules: [nightly] }\n        steps: [{ run: echo smoke }]\n      flaky_report:",
    );
    let error = self::error(&scheduled);
    assert!(
        error.contains("which is left out of scheduled pipeline `nightly`"),
        "{error}"
    );

    // Within it: the same patterns, or a plain branch they take.
    for triggers in ["{ pushes: ['**', '!main'] }", "{ pushes: [release] }"] {
        let narrowed = CONFIG.replace(
            "      flaky_report:",
            &format!("      smoke_test:\n        image: cimg/base:current\n        needs: [deploy_preview]\n        triggers: {triggers}\n        steps: [{{ run: echo smoke }}]\n      flaky_report:"),
        );
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &narrowed);
        repo.try_generate()
            .unwrap_or_else(|error| panic!("{triggers}: {error}"));
    }
}

#[test]
fn a_jobs_triggers_only_narrow_its_workflows() {
    let job = |triggers: &str| {
        format!(
            "provider: circleci\nworkflows:\n  ci:\n    triggers:\n      pushes: ['**', '!wip/**']\n      schedules:\n        - {{ name: nightly, cron: '0 3 * * *' }}\n    jobs:\n      deploy:\n        image: cimg/base:current\n        triggers: {triggers}\n        steps: [{{ run: make }}]\n"
        )
    };
    for (triggers, message) in [
        (
            "{ schedules: [weekly] }",
            "names schedule `weekly`, which its workflow's `triggers:` doesn't list",
        ),
        (
            "{ tags: ['v*'] }",
            "has `tags`, but its workflow's `triggers:` has none",
        ),
        (
            "{ pushes: [wip/x] }",
            "`pushes` names `wip/x`, which its workflow's `pushes` never takes",
        ),
        (
            "{ manual: true }",
            "has `manual: true`, but its workflow can't be started by hand",
        ),
        ("{ pull_requests: true }", "doesn't run on pull requests"),
        ("{}", "names no pipeline, so it would never run"),
        ("{ pushes: ['[a'] }", "isn't closed with"),
    ] {
        let error = error(&job(triggers));
        assert!(error.contains(message), "{triggers}: {error}");
    }
    let without = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      deploy:\n        image: cimg/base:current\n        triggers: { pushes: [main] }\n        steps: [{ run: make }]\n";
    assert!(
        error(without).contains("its workflow `ci` has none for them to narrow"),
        "{}",
        error(without)
    );
}

#[test]
fn github_actions_refuses_a_jobs_triggers() {
    let error = error(
        "provider: github\nworkflows:\n  ci:\n    triggers: { pushes: ['**'] }\n    jobs:\n      deploy:\n        image: ubuntu-latest\n        triggers: { pushes: [main] }\n        steps: [{ run: make }]\n",
    );
    assert!(
        error.contains("which GitHub Actions doesn't support yet, only CircleCI does"),
        "{error}"
    );
}

/// `cigen flags` told nothing about the pipeline (a setup job generated before `triggers:`)
/// can't say a limited job may run, so it leaves every one out.
#[test]
fn an_unknown_pipeline_leaves_every_limited_job_out() {
    let repo = fixture(CONFIG);
    repo.commit("Add the preview");
    let out = repo.path().join("flags");
    support::cigen()
        .args(["flags", "--out"])
        .arg(&out)
        .current_dir(repo.path())
        .assert()
        .success();
    let off = std::fs::read_to_string(out.join("off")).unwrap();
    assert!(
        off.contains("deploy_preview") && off.contains("flaky_report"),
        "{off}"
    );
    support::cigen()
        .args(["flags", "--out"])
        .arg(&out)
        .args(["--branch", "fix/typo", "--tag", ""])
        .current_dir(repo.path())
        .assert()
        .success();
    let off = std::fs::read_to_string(out.join("off")).unwrap();
    assert!(
        !off.contains("deploy_preview") && off.contains("flaky_report"),
        "{off}"
    );
    assert!(out.join("wanted").exists(), "the preview should run");
}

/// A plan that fails continues without the limited jobs (`ungated.yml`). On a feature branch,
/// where the preview should have run, the pipeline fails rather than pass as if it had.
#[test]
fn a_failed_plan_where_a_limited_job_should_run_fails() {
    let repo = fixture(CONFIG);
    let sha = repo.commit("Add the preview");
    let mut sim = simulator(&repo);
    sim.runner_env(
        "BASH_FUNC_cigen%%",
        "() { if [ \"$1\" = plan ]; then echo 'cigen plan broke' >&2; return 1; fi; command cigen \"$@\"; }",
    );
    let feature = sim
        .run_circleci(&push("fix/typo", &sha))
        .expect("run the pipeline");
    assert!(
        feature.ran("build") && !feature.ran("deploy_preview"),
        "{feature}"
    );
    assert_eq!(feature.job("setup").result, Outcome::Failure, "{feature}");
    assert_eq!(
        feature.job("cigen_gate").result,
        Outcome::Failure,
        "{feature}"
    );
    // On main nothing limited should run, so the same failure loses nothing.
    let main = sim
        .run_circleci(&push("main", &sha))
        .expect("run the pipeline");
    assert_eq!(main.job("setup").result, Outcome::Success, "{main}");
}

/// A job in the image a limited job builds pulls the tag the build pushes: left in a pipeline the
/// build is left out of, nothing would push it.
#[test]
fn a_job_in_a_limited_jobs_image_is_limited_too() {
    let config = |triggers: &str| {
        format!(
            "provider: circleci\nworkflows:\n  ci:\n    triggers:\n      pushes: ['**']\n      schedules:\n        - {{ name: weekly, cron: '0 3 * * 1' }}\n    jobs:\n      build_ci:\n        image: cimg/base:current\n        triggers: {{ schedules: [weekly] }}\n        inputs: ['docker/**']\n        image_output: {{ name: example/ci, tag: 'ci-{{hash}}' }}\n        steps:\n          - setup_remote_docker\n          - run: docker build -t \"$CIGEN_IMAGE\" docker && docker push \"$CIGEN_IMAGE\"\n      test:\n        image: {{ built_by: build_ci }}\n{triggers}        steps: [{{ run: make test }}]\n"
        )
    };
    let error = error(&config(""));
    assert!(
        error.contains("job `test` runs in the image `build_ci` builds, which is left out of every pipeline but schedule `weekly`, but `test` isn't, so nothing would push the tag it pulls"),
        "{error}"
    );
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config("        triggers: { schedules: [weekly] }\n"),
    )
    .write("docker/Dockerfile", "FROM scratch\n");
    repo.try_generate().unwrap();
}

/// Approvals on branches only: `build` has `hold` in its `after`, and `smoke` has `deploy_proxy`,
/// which waits for `approve_proxy` and never skips on a pass (no inputs).
const HELD: &str = "provider: circleci
workflows:
  ci:
    triggers: { pushes: ['**'] }
    jobs:
      hold:
        circleci: { type: approval }
        triggers: { pushes: ['**', '!main'] }
      build:
        image: cimg/base:current
        inputs: ['src/**']
        after: [hold]
        steps:
          - run: { name: Build, command: sh src/build.sh }
      approve_proxy:
        circleci: { type: approval }
        triggers: { pushes: ['**', '!main'] }
      deploy_proxy:
        image: cimg/base:current
        needs: [approve_proxy]
        triggers: { pushes: ['**', '!main'] }
        steps:
          - run: echo deploy
      smoke:
        image: cimg/base:current
        after: [deploy_proxy]
        steps:
          - run: echo smoke
";

/// On `main`, whose pipeline leaves the approvals out, `build` and `smoke` run without them, and
/// the plan holds: a second push skips `build` on its pass (#839). The plan used to count the
/// left-out approval as holding `build` back, fail, and run every job.
#[test]
fn jobs_after_left_out_approvals_run_without_them() {
    let repo = fixture(HELD);
    let mut sim = simulator(&repo);
    sim.hold_approval("hold").hold_approval("approve_proxy");
    let first = green(&mut sim, &push("main", &repo.commit("initial")));
    assert!(first.ran("build") && first.ran("smoke"), "{first}");
    assert!(!setup_log(&first).contains("can't plan"), "{first}");
    let again = green(&mut sim, &push("main", &repo.commit("nothing changed")));
    assert!(!again.ran("build"), "{again}");
}

/// On a branch the approvals are in the pipeline and hold: held, `build` waits for `hold`, and
/// `smoke` for `deploy_proxy` and so for `approve_proxy`. Approved, all of them run.
#[test]
fn approvals_in_the_pipeline_still_hold() {
    let repo = fixture(HELD);
    let mut sim = simulator(&repo);
    repo.commit("initial");
    repo.switch("feature", true);
    let sha = repo.commit("A change");
    let approved = green(&mut sim, &push("feature", &sha));
    for job in ["hold", "build", "approve_proxy", "deploy_proxy", "smoke"] {
        assert!(approved.ran(job), "{job}\n{approved}");
    }
    sim.hold_approval("hold").hold_approval("approve_proxy");
    let held = sim.run_circleci(&push("feature", &sha)).unwrap();
    assert_eq!(held.job("setup").result, Outcome::Success, "{held}");
    for job in ["build", "deploy_proxy", "smoke"] {
        assert!(!held.ran(job), "{job}\n{held}");
    }
}
