//! `main` after the queue hands on only a job that reads nothing of the `github` context or the
//! `GITHUB_*` variables but what every event shares (`cigen::github_events`), as do its
//! workflow's `env` and `defaults` and every job it needs. Any other job may have skipped work in
//! the merge group (a step only on `push`, a deploy on `main`) that it does on `main`, so `main`
//! runs it, and its push-only work with it. A job that reads nothing else still skips.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::planner::{green, ran, run, write_config};
use support::queue::{changed, merge_group, plan_log};

const PUBLISH: &str = "      publish:\n        image: rust:latest\n        inputs: ['src/**']\n";

/// The merge group of a change to `src/`, then the push of the same commit to `main`, with the
/// fixture's `build`, `test` and `docs` beside `jobs`; returns `main`'s run.
fn main_after_its_merge_group(settings: &str, jobs: &str) -> RunReport {
    let repo = FixtureRepo::new();
    write_config(&repo, "", settings, "", jobs);
    repo.write("src/build.sh", "echo building\n")
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("tests/test.sh", "echo testing\n")
        .write("docs/build.sh", "echo docs\n")
        .generate();
    let (mut sim, sha) = changed(&repo, |_| {});
    let group = run(&mut sim, &merge_group(1, &sha));
    green(&group);
    assert_eq!(group.job("publish").result, Outcome::Success, "{group}");
    let main = run(&mut sim, &support::skip::push(&sha));
    green(&main);
    main
}

/// `publish` ran on `main` and did its push-only work (printed `PUSHED`).
fn pushed(main: &RunReport, why: &str) {
    let publish = main.job("publish");
    assert_eq!(
        publish.result,
        Outcome::Success,
        "{why}\n{main}\n{}",
        plan_log(main)
    );
    assert!(
        publish.steps.iter().any(|step| step.log.contains("PUSHED")),
        "{why}\n{main}"
    );
}

#[test]
fn a_job_that_reads_the_event_or_ref_runs_on_main_after_its_merge_group() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (why, step) in [
        (
            "a step's if: on the event",
            "run: { name: Push only, command: 'echo PUSHED', if: \"github.event_name == 'push'\" }",
        ),
        (
            "a step's if: on the ref, in other case",
            "run: { name: Push only, command: 'echo PUSHED', if: \"GitHub.Ref == 'refs/heads/main'\" }",
        ),
        (
            "$GITHUB_EVENT_NAME in a script",
            "run: { name: Push only, command: '[ \"$GITHUB_EVENT_NAME\" != push ] || echo PUSHED' }",
        ),
        (
            "$GITHUB_WORKFLOW_REF, which ends in the ref",
            "run: { name: Push only, command: 'echo \"$GITHUB_WORKFLOW_REF\" | grep -q @refs/heads/main && echo PUSHED || echo not-main' }",
        ),
        (
            "git split over two lines with a backslash",
            r#"run: { name: Push only, command: "b=$(git \\\n  branch --show-current)\nif [ \"$b\" = main ]; then echo PUSHED; else echo not-main; fi" }"#,
        ),
        (
            "the branch's upstream, through git remote show",
            "run: { name: Push only, command: 'if git remote show origin | grep -q \"main merges\"; then echo PUSHED; else echo not-main; fi' }",
        ),
        (
            "the branch's config, through git config list",
            "run: { name: Push only, command: 'if git config list | grep -q \"^branch.main\"; then echo PUSHED; else echo not-main; fi' }",
        ),
        (
            "the branch's config, through git config --get-regexp",
            "run: { name: Push only, command: 'if git config --get-regexp \"^branch\" | grep -q \"^branch.main\"; then echo PUSHED; else echo not-main; fi' }",
        ),
        (
            "the branch actions/checkout made, through git",
            "run: { name: Push only, command: 'if [ \"$(git branch --show-current)\" = main ]; then echo PUSHED; else echo not-main; fi' }",
        ),
    ] {
        let jobs = format!(
            "{PUBLISH}        steps:\n          - run: {{ name: Build it, command: sh src/build.sh }}\n          - {step}\n"
        );
        let main = main_after_its_merge_group("", &jobs);
        pushed(&main, why);
        // The control: `build` and `test` read nothing else, and skip on the merge group's pass.
        assert!(ran(&main).is_empty(), "{why}\n{main}\n{}", plan_log(&main));
    }
}

/// The event handed on through a needed job's output: `event` reads it, so it isn't handed on,
/// and neither is `publish`, which needs it.
#[test]
fn a_job_that_needs_one_that_reads_the_event_runs_on_main() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let jobs = format!(
        "      event:\n        image: rust:latest\n        inputs: ['src/**']\n        github:\n          \
         outputs:\n            ev: \"${{{{ steps.e.outputs.ev }}}}\"\n        steps:\n          \
         - run: {{ name: Event, id: e, command: 'echo \"ev=$GITHUB_EVENT_NAME\" >> \"$GITHUB_OUTPUT\"' }}\n\
         {PUBLISH}        needs: [event]\n        steps:\n          \
         - run: {{ name: Push only, command: 'echo PUSHED', if: \"needs.event.outputs.ev == 'push'\" }}\n"
    );
    let main = main_after_its_merge_group("", &jobs);
    pushed(&main, "a need's output");
    assert!(ran(&main).is_empty(), "{main}\n{}", plan_log(&main));
}

/// The event read in the workflow's `env`, which every job runs with: no job is handed on.
#[test]
fn a_workflow_env_that_reads_the_event_runs_every_job_on_main() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let settings = "    github:\n      env:\n        EV: \"${{ github.event_name }}\"\n";
    let jobs = format!(
        "{PUBLISH}        steps:\n          - run: {{ name: Push only, command: '[ \"$EV\" != push ] || echo PUSHED' }}\n"
    );
    let main = main_after_its_merge_group(settings, &jobs);
    pushed(&main, "the workflow's env");
    assert_eq!(ran(&main), ["build", "test"], "{main}\n{}", plan_log(&main));
}

/// `kache` and `playwright` test the branch and the event only to decide whether a dependency
/// cache is saved, so a job that uses one is handed on like a plain job. The same test in a step
/// the user wrote (a deploy on `main`) still leaves the job out.
#[test]
fn a_modules_cache_save_condition_doesnt_leave_its_job_out() {
    let user = "      deploy:\n        image: rust:latest\n        inputs: ['src/**']\n        \
                steps:\n          - run: { name: Deploy, command: make deploy, \
                if: \"github.ref == 'refs/heads/main' && github.event_name == 'push'\" }\n      \
                saver:\n        image: rust:latest\n        inputs: ['src/**']\n        \
                steps:\n          - uses: actions/cache/save@v4\n            \
                if: \"github.ref == 'refs/heads/main'\"\n            \
                with: { path: out, key: out }\n";
    for (job, modules) in [("rusty", "[rust, kache]"), ("e2e", "[node, playwright]")] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
                 {job}:\n        image: ubuntu-24.04\n        modules: {modules}\n        \
                 inputs: ['src/**']\n        steps:\n          - run: make test\n{user}"
            ),
        )
        .write("src/lib.rs", "x\n")
        .write(
            "package.json",
            "{\"name\": \"x\", \"packageManager\": \"pnpm@10.0.0\", \"devDependencies\": {\"@playwright/test\": \"1.50.0\"}}\n",
        )
        .write(".nvmrc", "22\n")
        .write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("Cargo.toml", "[package]\nname = \"x\"\n")
        .write("Cargo.lock", "version = 4\n")
        .generate();
        let workflow =
            std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
        assert!(
            workflow.contains("github.ref == 'refs/heads/main'"),
            "{job}: its module tests the branch"
        );
        assert!(
            workflow.contains(&format!(
                "{}:",
                support::planner_steps::plan_output(&workflow, "queued", job)
            )),
            "{job}\n{workflow}"
        );
        // `deploy` and `saver` are planned too, but never handed on: only a module's own cache
        // save is read without its branch test, never the user's.
        for user in ["deploy", "saver"] {
            let queued = support::planner_steps::plan_output(&workflow, "queued", user);
            assert!(!workflow.contains(&format!("{queued}:")), "{job}: {user}");
        }
    }
}

/// A job that uses the `node` module, passed in its merge group, skips on `main`.
#[test]
fn a_node_module_job_its_merge_group_passed_skips_on_main() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let jobs = format!(
        "{PUBLISH}        modules: [node]\n        steps:\n          - run: {{ name: Build it, command: sh src/build.sh }}\n"
    );
    let repo = FixtureRepo::new();
    write_config(&repo, "", "", "", &jobs);
    repo.write("src/build.sh", "echo building\n")
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("tests/test.sh", "echo testing\n")
        .write("docs/build.sh", "echo docs\n")
        .write("package.json", "{\"name\": \"x\"}\n")
        .write(".nvmrc", "22\n")
        .write(
            "package-lock.json",
            "{\"name\": \"x\", \"lockfileVersion\": 3}\n",
        )
        .generate();
    let mut sim = support::skip::simulator(&repo);
    // mockci runs steps on the host: `npm` is a fake, its cache under `~/` as mockci needs.
    sim.stub_action("actions/setup-node", [])
        .provide_command(
            "npm",
            "if [ \"$1\" = config ]; then echo '~/.npm'; else echo \"npm $*\"; fi\n",
        )
        .expect("a fake npm");
    let base = repo.commit("initial");
    green(&run(&mut sim, &support::skip::push(&base)));
    repo.switch("feature", true);
    let sha = support::planner::change(&repo, "src/build.sh", "echo building, changed\n");
    let group = run(&mut sim, &merge_group(1, &sha));
    green(&group);
    assert_eq!(group.job("publish").result, Outcome::Success, "{group}");
    let main = run(&mut sim, &support::skip::push(&sha));
    green(&main);
    assert_eq!(
        main.job("publish").result,
        Outcome::Skipped,
        "{main}\n{}",
        plan_log(&main)
    );
}
