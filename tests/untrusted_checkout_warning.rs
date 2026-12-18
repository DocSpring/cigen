//! `cigen generate` warns when a workflow on a trigger that doesn't record (`pull_request_target`,
//! `issue_comment`, `workflow_run`, …) checks out a pull request's code while passes live in the
//! GitHub Actions cache: that code runs in the default branch's cache scope, and can save a pass
//! there that `main` would skip on. With an HTTP store, whose server checks the event, it doesn't.

mod support;

use support::cigen;
use support::fixture_repo::FixtureRepo;

const HEAD: &str = "${{ github.event.pull_request.head.sha }}";

/// The warnings `cigen generate` prints for a config whose workflow `ci` has `on` and job
/// `build` has `job`'s YAML, with `top` at the top of `config.yml`. A `top` that names a pass
/// store makes `ci` a `skip: planner` workflow. The planner leaves out a job that checks out
/// another `ref`, and a workflow with nothing planned has its own warning (`nothing_planned`):
/// that one is left out.
fn warnings(top: &str, on: &str, job: &str) -> String {
    let repo = FixtureRepo::new();
    let planner = if top.contains("pass_store") {
        "skip: planner\n"
    } else {
        ""
    };
    repo.write(".cigen/config.yml", &format!("provider: github\n{top}"))
        .write(
            ".cigen/workflows/ci.yml",
            &format!("{planner}github:\n  on: {on}\n"),
        )
        .write(".cigen/workflows/ci/jobs/build.yml", job)
        .write("build.sh", "echo building\n");
    let output = cigen()
        .args(["generate", "--config", ".cigen", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] != "nothing_planned")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A job with inputs, so its passes are kept somewhere, that checks out `reference`.
fn checkout_step(reference: &str) -> String {
    format!(
        "image: rust:latest\ninputs: [\"src/**\"]\nsteps:\n  - uses: actions/checkout@v6\n    with:\n      ref: \"{reference}\"\n  - run: sh build.sh\n"
    )
}

const STORE: &str = "pass_store:\n  url: https://store.example.com/cigen\n";

#[test]
fn it_warns_when_an_untrusted_trigger_checks_out_the_pull_requests_code() {
    let warning = warnings(
        "",
        "{ push: { branches: [main] }, pull_request_target: {} }",
        &checkout_step(HEAD),
    );
    assert!(warning.contains("workflow `ci`"), "{warning}");
    assert!(warning.contains("`pull_request_target`"), "{warning}");
    assert!(warning.contains("job `build`"), "{warning}");
    assert!(warning.contains(HEAD), "{warning}");
    assert!(warning.contains("`pass_store`"), "{warning}");
    assert_eq!(warning.lines().count(), 1, "{warning}");

    // The job's `checkout:` settings, and the other triggers, are seen too.
    let settings = warnings(
        "",
        "[issue_comment, workflow_run]",
        "image: rust:latest\ninputs: [\"src/**\"]\ncheckout:\n  ref: \"${{ github.head_ref }}\"\nsteps:\n  - run: sh build.sh\n",
    );
    assert!(
        settings.contains("`issue_comment`, `workflow_run`"),
        "{settings}"
    );

    // A job that checks out `main` first and the pull request after.
    let two = warnings(
        "",
        "pull_request_target",
        &checkout_step("main").replace(
            "  - run: sh build.sh\n",
            &format!("  - uses: actions/checkout@v6\n    with:\n      ref: \"{HEAD}\"\n  - run: sh build.sh\n"),
        ),
    );
    assert!(two.contains(HEAD), "{two}");

    // The action and its `ref` in any case, as GitHub matches them (#668).
    let capitalised = warnings(
        "",
        "pull_request_target",
        &checkout_step(HEAD)
            .replace("actions/checkout@v6", "Actions/Checkout@v6")
            .replace("      ref:", "      Ref:"),
    );
    assert!(capitalised.contains(HEAD), "{capitalised}");

    // `workflow_run`'s usual form.
    let run = warnings(
        "",
        "{ workflow_run: { workflows: [CI], types: [completed] } }",
        &checkout_step("${{ github.event.workflow_run.head_sha }}"),
    );
    assert!(run.contains("`workflow_run`"), "{run}");
}

#[test]
fn it_stays_quiet_otherwise() {
    // A `pull_request_target` workflow that builds the default branch's code.
    let plain = "image: rust:latest\nsteps:\n  - run: sh build.sh\n";
    assert_eq!(warnings("", "pull_request_target", plain), "");
    assert_eq!(
        warnings("", "pull_request_target", &checkout_step("main")),
        ""
    );
    // The pull request's code under triggers that record in its own scope.
    assert_eq!(
        warnings("", "[push, pull_request]", &checkout_step(HEAD)),
        ""
    );
    // An HTTP store's server refuses passes from these triggers itself.
    assert_eq!(
        warnings(STORE, "pull_request_target", &checkout_step(HEAD)),
        ""
    );
}

/// A pass store keeps only `skip: planner` workflows' passes: another workflow's in-job markers
/// are still in the cache, so the warning stays.
#[test]
fn a_pass_store_doesnt_cover_another_workflows_markers() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: github\n{STORE}"))
        .write(
            ".cigen/workflows/ci.yml",
            "skip: planner\ngithub:\n  on: pull_request_target\n",
        )
        .write(".cigen/workflows/ci/jobs/build.yml", &checkout_step(HEAD))
        .write(
            ".cigen/workflows/lint.yml",
            "github:\n  on: [push, pull_request]\n",
        )
        .write(
            ".cigen/workflows/lint/jobs/lint.yml",
            "image: rust:latest\ninputs: [\"src/**\"]\nsteps:\n  - run: sh lint.sh\n",
        )
        .write("build.sh", "echo building\n")
        .write("lint.sh", "echo linting\n");
    let output = cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("job `build` checks out"), "{stderr}");
    assert!(stderr.contains("(job `lint`,"), "{stderr}");
}

/// With `--format json`, the warning is data with a stable code, beside the files written.
#[test]
fn as_json_the_warning_has_its_code() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci.yml",
            "github:\n  on: pull_request_target\n",
        )
        .write(".cigen/workflows/ci/jobs/build.yml", &checkout_step(HEAD))
        .write("build.sh", "echo building\n");
    let output = cigen()
        .args(["generate", "--config", ".cigen", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{report}");
    assert_eq!(warnings[0]["code"], "untrusted_checkout", "{report}");
    assert!(
        warnings[0]["message"].as_str().unwrap().contains(HEAD),
        "{report}"
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("warning:"));
}
