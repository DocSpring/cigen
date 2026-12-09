//! A job that always runs makes every planned job it `needs` run too (#557): an `alls-green`
//! style gate kept from before the conversion, with `needs` over every job, silently turns all
//! skipping off. `cigen validate` warns (`needs_force_runs` in `--format json`), names the jobs,
//! and suggests `after` or `cigen_gate` as the required check.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// A planner workflow with `build` and `test` (both planned) and `jobs`, the other jobs' YAML.
fn repo(jobs: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n      \
             test:\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Test, command: sh src/build.sh }}\n{jobs}"
        ),
    )
    .write("src/build.sh", "echo building\n");
    repo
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

/// A required gate over `build` and `test` that reads every need's result, as alls-green does.
fn alls_green() -> String {
    format!(
        "      required:\n        needs: [build, test]\n        github: {{ if: always() }}\n        \
         steps:\n          - name: All green\n            uses: re-actors/alls-green@{SHA}\n            \
         with:\n              jobs: ${{{{ toJSON(needs) }}}}\n"
    )
}

/// A job that only waits for `build` and `test`, over `needs_key` (`needs` or `after`).
fn waiting(needs_key: &str) -> String {
    format!(
        "      publish:\n        {needs_key}: [build, test]\n        \
         steps:\n          - run: {{ name: Publish, command: echo done }}\n"
    )
}

#[test]
fn an_alls_green_gate_over_planned_jobs_is_named() {
    let found = warnings(&repo(&alls_green()));
    assert_eq!(found.len(), 1, "{found:?}");
    let message = &found[0];
    for part in [
        "job `required` runs on every commit",
        "`build` and `test`, so they run on every commit too and never skip",
        "`toJSON(needs)`",
        "make `cigen_gate` the required check",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
    // `after` would be refused: the gate reads every need's results.
    assert!(!message.contains("in its `after`"), "{message}");
}

#[test]
fn a_job_that_takes_nothing_is_told_to_use_after() {
    let found = warnings(&repo(&waiting("needs")));
    assert_eq!(found.len(), 1, "{found:?}");
    let message = &found[0];
    for part in [
        "job `publish` runs on every commit",
        "list them in its `after` instead of `needs`",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
    assert!(!message.contains("cigen_gate"), "{message}");
}

/// `cigen explain` says why a planned job runs on every commit all the same.
#[test]
fn explain_names_the_job_that_makes_a_planned_one_run() {
    let gated = repo(&alls_green());
    let output = support::cigen()
        .current_dir(gated.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains(
            "Planned, but it runs on every commit: `required` always runs and needs `test`"
        ),
        "{text}"
    );
    let ordered = repo(&waiting("after"));
    let output = support::cigen()
        .current_dir(ordered.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("Planned, but"), "{text}");
}

#[test]
fn a_job_that_reads_a_needs_outputs_is_left_out() {
    let deploy = "      deploy:\n        needs: [build, test]\n        \
                  steps:\n          - run: { name: Deploy, command: 'echo ${{ needs.build.outputs.image }}' }\n";
    let found = warnings(&repo(deploy));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("job `deploy`") && found[0].contains("`test`"),
        "{found:?}"
    );
    assert!(!found[0].contains("`build`"), "{found:?}");
}

#[test]
fn after_on_failure_or_unplanned_says_nothing() {
    let failure = "      notify:\n        needs: [build, test]\n        github: { if: failure() }\n        \
                   steps:\n          - run: { name: Notify, command: echo failed }\n";
    // A need the planner doesn't plan runs anyway: nothing to say.
    let unplanned = "      lint:\n        steps:\n          - run: { name: Lint, command: echo lint }\n      \
                     report:\n        needs: [lint]\n        \
                     steps:\n          - run: { name: Report, command: echo done }\n";
    for jobs in [waiting("after"), failure.to_string(), unplanned.to_string()] {
        assert_eq!(warnings(&repo(&jobs)), Vec::<String>::new(), "{jobs}");
    }
}

/// A job that downloads what a need uploads uses it: only the other need is named.
#[test]
fn a_need_whose_artifact_is_downloaded_is_left_out() {
    let repo = repo(&format!(
        "      collect:\n        needs: [build, test]\n        \
         steps:\n          - name: Get\n            uses: actions/download-artifact@{SHA}\n            \
         with:\n              name: out\n"
    ));
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    let upload = format!(
        "          - run: {{ name: Build, command: sh src/build.sh }}\n          \
         - name: Keep\n            uses: actions/upload-artifact@{SHA}\n            \
         with: {{ name: out, path: out }}\n      test:"
    );
    repo.write(
        ".cigen/config.yml",
        &config.replacen(
            "          - run: { name: Build, command: sh src/build.sh }\n      test:",
            &upload,
            1,
        ),
    );
    let found = warnings(&repo);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`needs` `test`"), "{found:?}");
    assert!(!found[0].contains("`build`"), "{found:?}");
}
