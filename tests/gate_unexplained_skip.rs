//! `cigen_gate` fails on a job that skipped for no reason a skip may have (`cigen::gate`), and
//! passes every skip one of those reasons explains: one scenario per reason, in mockci. Before
//! the check, the gate took any `skipped` as fine, so a job a broken condition skipped left it
//! green with the job never run.
//!
//! The workflow: `lint` is planned; `images` has no inputs, so the planner leaves it out, and
//! runs `after` lint; `deploy` needs images and runs only on main (its own `if`); `notify` needs
//! deploy and has no `if` of its own.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{break_planner, change, green, run};
use support::playwright::pr;
use support::skip::{push, simulator};

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         lint:\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Lint, command: sh src/lint.sh }\n      \
         images:\n        after: [lint]\n        steps:\n          \
         - run: { name: Images, command: echo images }\n      \
         deploy:\n        needs: [images]\n        github:\n          \
         if: github.ref == 'refs/heads/main'\n        steps:\n          \
         - run: { name: Deploy, command: echo deploy }\n      \
         notify:\n        needs: [deploy]\n        steps:\n          \
         - run: { name: Notify, command: echo notify }\n",
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    repo
}

fn started() -> (FixtureRepo, Simulator) {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    for job in ["lint", "images", "deploy", "notify"] {
        assert_eq!(first.job(job).result, Outcome::Success, "{job}\n{first}");
    }
    (repo, sim)
}

/// The gate failed, and its check said why: each of `expected` appears in its log.
fn gate_failed_with(run: &RunReport, expected: &[&str]) {
    let gate = run.job("cigen_gate");
    assert_eq!(gate.result, Outcome::Failure, "{run}");
    let log = &gate.step("Check the jobs' results").log;
    for text in expected {
        assert!(
            log.contains(text),
            "`{text}` isn't in the check's log\n{run}"
        );
    }
}

#[test]
fn a_job_the_plan_skipped_passes_the_gate() {
    let (repo, mut sim) = started();
    let report = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
    green(&report);
    assert_eq!(report.job("lint").result, Outcome::Skipped, "{report}");
    assert_eq!(report.job("images").result, Outcome::Success, "{report}");
}

/// On a pull request, `deploy`'s own `if` is false, and `notify`, which needs it, skips with it.
#[test]
fn a_job_whose_own_if_is_false_and_the_jobs_after_it_pass_the_gate() {
    let (repo, mut sim) = started();
    let report = run(
        &mut sim,
        &pr(&change(&repo, "src/lint.sh", "echo lint 2\n")),
    );
    green(&report);
    assert_eq!(report.job("images").result, Outcome::Success, "{report}");
    assert_eq!(report.job("deploy").result, Outcome::Skipped, "{report}");
    assert_eq!(report.job("notify").result, Outcome::Skipped, "{report}");
}

/// A failed need fails the gate itself; the jobs that skipped behind it need no reason of their
/// own, and the check names only the failure.
#[test]
fn a_skip_behind_a_failed_need_fails_the_gate_through_the_need() {
    let (repo, mut sim) = started();
    let report = run(&mut sim, &push(&change(&repo, "src/lint.sh", "exit 1\n")));
    assert_eq!(report.job("images").result, Outcome::Skipped, "{report}");
    gate_failed_with(&report, &["`lint` failed"]);
    let log = &report.job("cigen_gate").step("Check the jobs' results").log;
    assert!(!log.contains("was skipped"), "{report}");
}

/// A left-out job whose condition went wrong (here, rewritten to `false`) skips with no plan or
/// `if` to explain it: the gate fails and names it.
#[test]
fn a_left_out_job_that_skips_unexplained_fails_the_gate() {
    let (repo, mut sim) = started();
    let sha = break_planner(
        &repo,
        "      run: echo images\n    if: ${{ !cancelled() && (needs.lint.result == 'success' || needs.cigen_plan.outputs.plan_lint == 'skip') }}\n",
        "      run: echo images\n    if: ${{ false }}\n",
    );
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("images").result, Outcome::Skipped, "{report}");
    gate_failed_with(
        &report,
        &["`images` was skipped, but it should have run: the planner leaves it out"],
    );
    // `deploy` has an `if` of its own, which the gate evaluates again in the case this run gave
    // it: `images` skipped, so GitHub's `success()` before it is false, and its `if` explains
    // its skip. `images` is the job named.
    let log = &report.job("cigen_gate").step("Check the jobs' results").log;
    assert!(
        !log.contains("`deploy` was skipped"),
        "deploy's own `if` is false after a skip\n{report}"
    );
}

/// Known problem 50: `deploy`'s own `if` is true on a push to main, and every job it needs
/// passed, but a part cigen generated (here, its whole rendered `if`, rewritten to `false`)
/// skipped it. The gate evaluates `deploy`'s own `if` again, finds it true, and fails. Before,
/// any `if` of its own that may be false excused the skip, and the gate was green with `deploy`
/// never run.
#[test]
fn a_job_skipped_while_its_own_if_was_true_fails_the_gate() {
    let (repo, mut sim) = started();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let block = &workflow[workflow.find("\n  deploy:\n").expect("a deploy job")..];
    let line = (block.lines())
        .find(|line| line.starts_with("    if: "))
        .expect("deploy's if");
    let sha = break_planner(&repo, &format!("{line}\n"), "    if: ${{ false }}\n");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("images").result, Outcome::Success, "{report}");
    assert_eq!(report.job("deploy").result, Outcome::Skipped, "{report}");
    gate_failed_with(
        &report,
        &[
            "`deploy` was skipped, but it should have run: the planner leaves it out, so it runs \
           on every commit, its own `if` was true in this run",
        ],
    );
}

/// A planned job whose plan was `run` but that skipped anyway fails the gate.
#[test]
fn a_planned_job_that_skips_against_its_plan_fails_the_gate() {
    let (repo, mut sim) = started();
    repo.write("src/lint.sh", "echo lint 2\n");
    let sha = break_planner(
        &repo,
        "    if: ${{ !cancelled() && needs.cigen_plan.outputs.plan_lint != 'skip' }}\n",
        "    if: ${{ false }}\n",
    );
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("lint").result, Outcome::Skipped, "{report}");
    gate_failed_with(
        &report,
        &["`lint` was skipped, but it should have run: the plan for it was `run`"],
    );
}

/// A planner that crashes makes no plan: every job runs, and the gate passes on their results.
#[test]
fn a_crashed_planner_never_fails_the_gate() {
    let (repo, mut sim) = started();
    let sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        exit 3\n        cigen plan --github-hashes",
    );
    let report = run(&mut sim, &push(&sha));
    assert_eq!(
        report.job("cigen_plan").result,
        Outcome::Failure,
        "{report}"
    );
    green(&report);
    for job in ["lint", "images", "deploy", "notify"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}\n{report}");
    }
}

/// A planner that times out ends `cancelled` without cancelling the run (as on GitHub): every
/// job runs, and the gate passes on their results.
#[test]
fn a_planner_that_times_out_never_fails_the_gate() {
    let (repo, mut sim) = started();
    let sha = break_planner(
        &repo,
        "  cigen_plan:\n",
        "  cigen_plan:\n    timeout-minutes: 10\n",
    );
    sim.time_out_during("cigen_plan", "Plan the jobs");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(
        report.job("cigen_plan").result,
        Outcome::Cancelled,
        "{report}"
    );
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    for job in ["lint", "images", "deploy", "notify"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}\n{report}");
    }
}

/// When cigen can't be installed on the gate's runner (here, its install step downloads from a
/// release that doesn't exist), the check can't judge the jobs, so the gate fails and says so.
/// A cigen the runner already has on its `PATH` (a self-hosted runner's, here one that passes
/// anything) never stands in for the one that failed to install.
#[test]
fn the_gate_fails_closed_when_cigen_cant_be_installed() {
    let (repo, mut sim) = started();
    // The end of the gate's install step: the only one followed by the gate's record step.
    let install_end = "      continue-on-error: true\n      shell: bash\n    - name: Record the jobs that passed\n";
    let sha = break_planner(
        &repo,
        install_end,
        &install_end.replace(
            "    - name: Record the jobs that passed",
            "      env:\n        CIGEN_RELEASE_URL: file:///nonexistent\n    \
             - name: An old cigen on the runner\n      \
             run: |\n        mkdir -p \"$PWD/.old-cigen\"\n        \
             printf '#!/bin/sh\\nexit 0\\n' > \"$PWD/.old-cigen/cigen\"\n        \
             chmod +x \"$PWD/.old-cigen/cigen\"\n        \
             echo \"$PWD/.old-cigen\" >> \"$GITHUB_PATH\"\n    \
             - name: Record the jobs that passed",
        ),
    );
    let report = run(&mut sim, &push(&sha));
    let gate = report.job("cigen_gate");
    assert_eq!(
        gate.step("An old cigen on the runner").outcome,
        Outcome::Success,
        "{report}"
    );
    gate_failed_with(&report, &["cigen couldn't be installed on this runner"]);
}

/// Sets `job`'s `if` in the generated workflow, as a condition gone wrong would, and commits it.
fn with_if(repo: &FixtureRepo, job: &str, condition: &str) -> String {
    let path = repo.path().join(".github/workflows/ci.yml");
    let mut workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    workflow["jobs"][job]["if"] = serde_yaml::Value::from(condition);
    std::fs::write(&path, serde_yaml::to_string(&workflow).unwrap()).unwrap();
    repo.commit("break a condition")
}

/// On main, `deploy`'s own `if` is true and it runs: `notify`, after it, should run too. A
/// condition gone wrong that skips it fails the gate, though `deploy` has an `if` of its own.
#[test]
fn a_skip_after_a_conditional_job_that_ran_fails_the_gate() {
    let (repo, mut sim) = started();
    let sha = with_if(&repo, "notify", "${{ false }}");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("deploy").result, Outcome::Success, "{report}");
    assert_eq!(report.job("notify").result, Outcome::Skipped, "{report}");
    gate_failed_with(
        &report,
        &["`notify` was skipped, but it should have run: the planner leaves it out"],
    );
}

/// `cleanup` runs `always()`, and `summary` needs it. An `if` of status functions only can't be
/// false while the run goes on, so it explains no skip: not `cleanup`'s, nor `summary`'s after it.
#[test]
fn an_always_job_and_the_jobs_after_it_never_skip_unexplained() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         lint:\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Lint, command: sh src/lint.sh }\n      \
         cleanup:\n        needs: [lint]\n        github:\n          if: always()\n        \
         steps:\n          - run: { name: Cleanup, command: echo cleanup }\n      \
         summary:\n        needs: [cleanup]\n        steps:\n          \
         - run: { name: Summary, command: echo summary }\n",
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));

    let sha = with_if(&repo, "summary", "${{ false }}");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("cleanup").result, Outcome::Success, "{report}");
    gate_failed_with(&report, &["`summary` was skipped, but it should have run"]);

    let sha = with_if(&repo, "cleanup", "${{ false }}");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("cleanup").result, Outcome::Skipped, "{report}");
    gate_failed_with(&report, &["`cleanup` was skipped, but it should have run"]);
}

/// `lint`, then `deploy` (main only), then `report` with `if` as its own condition.
fn after_a_main_only_job(condition: &str) -> (FixtureRepo, Simulator) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             lint:\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Lint, command: sh src/lint.sh }}\n      \
             deploy:\n        needs: [lint]\n        github:\n          \
             if: github.ref == 'refs/heads/main'\n        steps:\n          \
             - run: {{ name: Deploy, command: echo deploy }}\n      \
             report:\n        needs: [deploy]\n        github:\n          if: \"{condition}\"\n        \
             steps:\n          - run: {{ name: Report, command: echo report }}\n"
        ),
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));
    (repo, sim)
}

/// On a pull request `deploy` skips for its own `if`. A `report` whose `if` is still true then
/// (`always()`, `!failure()`) runs anyway, so a condition gone wrong that skips it fails the
/// gate; one that's false then (`success() || failure()`) skips with `deploy`, and passes.
#[test]
fn a_job_that_runs_past_a_skipped_need_fails_the_gate_when_it_skips() {
    for condition in ["${{ always() }}", "${{ !failure() }}"] {
        let (repo, mut sim) = after_a_main_only_job(condition);
        let report = run(
            &mut sim,
            &pr(&change(&repo, "src/lint.sh", "echo lint 2\n")),
        );
        green(&report);
        assert_eq!(
            report.job("deploy").result,
            Outcome::Skipped,
            "{condition}\n{report}"
        );
        assert_eq!(
            report.job("report").result,
            Outcome::Success,
            "{condition}\n{report}"
        );

        with_if(&repo, "report", "${{ false }}");
        let report = run(
            &mut sim,
            &pr(&change(&repo, "src/lint.sh", "echo lint 3\n")),
        );
        assert_eq!(
            report.job("report").result,
            Outcome::Skipped,
            "{condition}\n{report}"
        );
        gate_failed_with(&report, &["`report` was skipped, but it should have run"]);
    }

    let (repo, mut sim) = after_a_main_only_job("${{ success() || failure() }}");
    let report = run(
        &mut sim,
        &pr(&change(&repo, "src/lint.sh", "echo lint 2\n")),
    );
    assert_eq!(report.job("report").result, Outcome::Skipped, "{report}");
    green(&report);
}

/// The test-report pattern: `report` needs `lint` and keeps its own `if`, which calls
/// `failure()`, so GitHub's `success()` in it is false when the plan skipped `lint`, and `report`
/// skips with it. That skip is explained: a README-only change keeps the gate green.
#[test]
fn a_job_that_keeps_its_own_if_may_skip_with_a_need_the_plan_skipped() {
    for condition in [
        "${{ success() || failure() }}",
        "${{ !cancelled() && success() }}",
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
                 lint:\n        inputs: ['src/**']\n        steps:\n          \
                 - run: {{ name: Lint, command: sh src/lint.sh }}\n      \
                 report:\n        needs: [lint]\n        github:\n          if: \"{condition}\"\n        \
                 steps:\n          - run: {{ name: Report, command: echo report }}\n"
            ),
        )
        .write("src/lint.sh", "echo lint\n")
        .generate();
        let mut sim = simulator(&repo);
        green(&run(&mut sim, &push(&repo.commit("initial"))));
        let report = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
        assert_eq!(
            report.job("lint").result,
            Outcome::Skipped,
            "{condition}\n{report}"
        );
        assert_eq!(
            report.job("report").result,
            Outcome::Skipped,
            "{condition}\n{report}"
        );
        green(&report);
    }
}

/// GitHub's own `success()` reads every job further up. With nothing broken, a job after an
/// `always()` job skips with a skip two jobs up, and the gate stays green: after a plan skip
/// (`lint`, then `build` on `always()`, then `report` on `success() || failure()`), and after a
/// main-only job on a pull request (`deploy`, then `notify` on `always()`, then `after`, with no
/// `if` and nothing planned before it).
#[test]
fn a_skip_further_up_the_chain_explains_a_jobs_skip() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         lint:\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Lint, command: sh src/lint.sh }\n      \
         build:\n        needs: [lint]\n        github:\n          if: always()\n        steps:\n          \
         - run: { name: Build, command: echo build }\n      \
         report:\n        needs: [build]\n        github:\n          if: success() || failure()\n        \
         steps:\n          - run: { name: Report, command: echo report }\n      \
         deploy:\n        github:\n          if: github.ref == 'refs/heads/main'\n        steps:\n          \
         - run: { name: Deploy, command: echo deploy }\n      \
         notify:\n        needs: [deploy]\n        github:\n          if: always()\n        steps:\n          \
         - run: { name: Notify, command: echo notify }\n      \
         after:\n        needs: [notify]\n        steps:\n          - run: { name: After, command: echo after }\n",
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));
    let report = run(&mut sim, &pr(&change(&repo, "README.md", "unrelated\n")));
    for (job, result) in [
        ("lint", Outcome::Skipped),
        ("build", Outcome::Success),
        ("report", Outcome::Skipped),
        ("deploy", Outcome::Skipped),
        ("notify", Outcome::Success),
        ("after", Outcome::Skipped),
    ] {
        assert_eq!(report.job(job).result, result, "{job}\n{report}");
    }
    green(&report);
}
