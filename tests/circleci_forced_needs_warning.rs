//! On CircleCI too, a job that always runs keeps every job with `inputs` it `needs` (#1077): the
//! plan keeps each job a staying job requires. `cigen validate` warns (`needs_force_runs`) when
//! the job takes nothing cigen knows of from the need, and suggests `after` or `artifacts`. `cigen explain` says why the needed
//! job runs on every commit.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// `unit_tests` (with `inputs`) and `jobs`, the other jobs' YAML, on CircleCI.
fn repo(jobs: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
             unit_tests:\n        image: cimg/base:current\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Test, command: sh src/test.sh }}\n{jobs}"
        ),
    )
    .write("src/test.sh", "echo testing\n");
    repo
}

/// A status job that runs on every commit (`skip: false`), over `needs_key` (`needs` or `after`).
fn report_status(needs_key: &str) -> String {
    format!(
        "      report_status:\n        image: cimg/base:current\n        skip: false\n        \
         {needs_key}: [unit_tests]\n        \
         steps:\n          - run: {{ name: Report, command: echo reported }}\n"
    )
}

/// `cigen validate --format json`'s warnings with code `needs_force_runs`.
fn warnings(repo: &FixtureRepo) -> Vec<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{report}");
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "needs_force_runs")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

fn explain(repo: &FixtureRepo, job: &str) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", job])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_job_that_always_runs_and_takes_nothing_is_told_to_use_after() {
    let found = warnings(&repo(&report_status("needs")));
    assert_eq!(found.len(), 1, "{found:?}");
    let message = &found[0];
    for part in [
        "job `report_status` runs on every commit (it has no `inputs`)",
        "`needs` `unit_tests`, so it runs on every commit too and never skips",
        "list it in its `after` instead of `needs`",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
}

#[test]
fn explain_names_the_job_that_keeps_it_running() {
    let text = explain(&repo(&report_status("needs")), "unit_tests");
    assert!(
        text.contains(
            "Planned, but it runs on every commit: `report_status` always runs and needs `unit_tests`"
        ),
        "{text}"
    );
    let text = explain(&repo(&report_status("after")), "unit_tests");
    assert!(!text.contains("Planned, but"), "{text}");
}

/// `after`, a job that attaches the workspace the need persists to, an approval, and a need that
/// always runs itself: nothing to say.
#[test]
fn after_a_consumer_an_approval_or_an_unplanned_need_says_nothing() {
    let workspace = "      package:\n        image: cimg/base:current\n        needs: [unit_tests]\n        \
                     steps:\n          - attach_workspace: { at: . }\n          \
                     - run: { name: Package, command: ls }\n";
    let approval =
        "      hold:\n        needs: [unit_tests]\n        circleci: { type: approval }\n";
    let unplanned = "      lint:\n        image: cimg/base:current\n        \
                     steps:\n          - run: { name: Lint, command: echo lint }\n      \
                     report:\n        image: cimg/base:current\n        skip: false\n        needs: [lint]\n        \
                     steps:\n          - run: { name: Report, command: echo done }\n";
    for jobs in [
        report_status("after"),
        approval.to_string(),
        unplanned.to_string(),
    ] {
        assert_eq!(warnings(&repo(&jobs)), Vec::<String>::new(), "{jobs}");
    }
    // The workspace holds what `unit_tests` persists, so `package` uses it.
    let persisting = repo(workspace);
    let config = std::fs::read_to_string(persisting.path().join(".cigen/config.yml")).unwrap();
    persisting.write(
        ".cigen/config.yml",
        &config.replacen(
            "command: sh src/test.sh }\n",
            "command: sh src/test.sh }\n          - persist_to_workspace: { root: ., paths: [src] }\n",
            1,
        ),
    );
    assert_eq!(warnings(&persisting), Vec::<String>::new());
    // cigen can't tell all a workspace holds, so a job that attaches one may use the need's work.
    assert_eq!(warnings(&repo(workspace)), Vec::<String>::new());
}

/// A cache step of the job's own (#1097): cigen can't tell what it restores, here a cache the
/// need saves from a script, so following `after` could leave the job on a cache from an earlier
/// pipeline. No warning.
#[test]
fn a_job_with_its_own_restore_cache_step_gets_no_warning() {
    let build = |restore: &str| {
        format!(
            "      build_image:\n        image: cimg/base:current\n        skip: false\n        \
             needs: [unit_tests]\n        steps:\n{restore}          \
             - run: {{ name: Build, command: echo build }}\n"
        )
    };
    let restore = "          - restore_cache: { keys: ['assets-{{ .Revision }}'] }\n";
    assert_eq!(warnings(&repo(&build(restore))), Vec::<String>::new());
    // Without the step, the warning names both ways out.
    let found = warnings(&repo(&build("")));
    assert_eq!(found.len(), 1, "{found:?}");
    for part in [
        "`build_image` takes nothing cigen knows of from `unit_tests`",
        "list it in its `after` instead of `needs`",
        "declare them in the `artifacts` of `unit_tests`",
    ] {
        assert!(found[0].contains(part), "{part}: {}", found[0]);
    }
}

/// A cache step inside a project command the job calls, here through a second command (#1097),
/// counts as the job's own: the need saves that cache, and `after` would leave the job on an
/// earlier pipeline's.
#[test]
fn a_restore_step_inside_the_jobs_own_commands_counts() {
    let repo = |call: &str| {
        let repo = repo(&format!(
            "      build_image:\n        image: cimg/base:current\n        skip: false\n        \
             needs: [unit_tests]\n        steps:\n          - {call}\n          \
             - run: {{ name: Build, command: echo build }}\n"
        ));
        let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
        let config = config.replacen(
            "command: sh src/test.sh }\n",
            "command: sh src/test.sh }\n          \
             - save_cache: { key: 'build-{{ .Revision }}', paths: [dist] }\n",
            1,
        );
        repo.write(
            ".cigen/config.yml",
            &format!(
                "commands:\n  restore_build_output:\n    steps:\n      - fetch_build_cache\n  \
                 fetch_build_cache:\n    steps:\n      \
                 - restore_cache: {{ keys: ['build-{{{{ .Revision }}}}'] }}\n  \
                 announce:\n    steps:\n      - run: {{ name: Announce, command: echo hi }}\n{config}"
            ),
        );
        repo
    };
    assert_eq!(
        warnings(&repo("restore_build_output")),
        Vec::<String>::new()
    );
    // A command with no restore step still leaves the warning.
    assert_eq!(warnings(&repo("announce")).len(), 1);
}
