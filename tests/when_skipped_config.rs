//! A job's `when_skipped:` (#545, and on CircleCI #573): validate refuses a stand-in that can
//! never run, or that takes what the skipped job makes, and each refusal names the fix.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// `lint`, with `lint_extra` under it, in a GitHub `skip: planner` workflow; `providers` replaces
/// the provider line when set.
fn config(providers: &str, lint_extra: &str) -> String {
    let providers = if providers.is_empty() {
        "provider: github\n"
    } else {
        providers
    };
    format!(
        "{providers}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         lint:\n{lint_extra}        steps:\n          - run: make lint\n"
    )
}

const INPUTS: &str = "        inputs: ['src/**']\n";
const STAND_IN: &str = "        when_skipped:\n          steps:\n            - run: echo skipped\n";

/// Validates `config` and returns its `invalid_when_skipped` errors.
fn refusals(config: &str) -> Vec<Json> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|error| error["code"] == "invalid_when_skipped")
        .collect()
}

/// The one refusal of `config`, which says `text`.
fn refused(config: &str, text: &str) -> Json {
    let errors = refusals(config);
    assert_eq!(errors.len(), 1, "{errors:#?}");
    let error = errors[0].clone();
    assert!(
        error["message"].as_str().unwrap().contains(text),
        "the message lacks {text:?}: {error}"
    );
    assert!(error["suggestion"].as_str().is_some(), "{error}");
    let path: Vec<&str> = error["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part.as_str().unwrap())
        .collect();
    assert_eq!(path, ["workflows", "ci", "jobs", "lint", "when_skipped"]);
    error
}

#[test]
fn a_stand_in_on_a_job_that_skips_is_accepted() {
    assert_eq!(
        refusals(&config("", &format!("{INPUTS}{STAND_IN}"))),
        Vec::<Json>::new()
    );
}

#[test]
fn a_job_with_no_inputs_never_skips() {
    refused(&config("", STAND_IN), "it has no `inputs`");
}

#[test]
fn an_always_run_job_never_skips() {
    refused(
        &config("", &format!("{INPUTS}        always_run: true\n{STAND_IN}")),
        "it sets `always_run`",
    );
}

#[test]
fn circleci_takes_a_stand_in() {
    let yaml = config(
        "provider: [github, circleci]\n",
        &format!("{INPUTS}{STAND_IN}"),
    );
    assert_eq!(refusals(&yaml), Vec::<Json>::new(), "{yaml}");
}

#[test]
fn a_stand_in_needs_steps() {
    refused(
        &config(
            "",
            &format!("{INPUTS}        when_skipped:\n          steps: []\n"),
        ),
        "has no steps",
    );
}

/// The stand-in waits for the planner alone: the job didn't run, and its needs may not have.
#[test]
fn a_stand_in_reads_no_needs() {
    for read in [
        "${{ needs.build.outputs.version }}",
        "${{ needs['build'].result }}",
        "${{ toJSON(needs) }}",
    ] {
        refused(
            &config(
                "",
                &format!(
                    "{INPUTS}        when_skipped:\n          steps:\n            - run: echo \"{read}\"\n"
                ),
            ),
            "reads the `needs` context",
        );
    }
}

#[test]
fn a_stand_in_downloads_no_artifacts() {
    refused(
        &config(
            "",
            &format!(
                "{INPUTS}        when_skipped:\n          steps:\n            - uses: actions/download-artifact@v4\n              with: {{ name: dist }}\n"
            ),
        ),
        "downloads artifacts",
    );
}

/// `checkout` is a boolean, and a stand-in has no other key.
#[test]
fn a_stand_in_has_only_checkout_and_steps() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config(
            "",
            &format!("{INPUTS}        when_skipped:\n          name: x\n          steps:\n            - run: echo\n"),
        ),
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("name"), "{text}");
}

/// `explain` names the job that runs the stand-in's steps: its own job under the planner, the
/// job itself when it checks its own pass.
#[test]
fn explain_names_the_stand_in() {
    for (skip, stand_in, text) in [
        (
            "planner",
            "cigen_skipped_lint",
            "in the job `cigen_skipped_lint`",
        ),
        ("in_job", "lint", "after its skip step"),
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            "cigen.yml",
            &config("", &format!("{INPUTS}{STAND_IN}"))
                .replace("skip: planner", &format!("skip: {skip}")),
        );
        let explain = |format: &str| {
            let output = support::cigen()
                .current_dir(repo.path())
                .args(["explain", "lint", "--format", format])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let json: Json = serde_json::from_str(&explain("json")).unwrap();
        assert_eq!(json["stand_in"], stand_in, "{json}");
        let text_out = explain("text");
        assert!(text_out.contains(text), "{text_out}");
    }
}

/// A job the planner leaves to check its own pass, for any reason (here a runner it can't
/// resolve), runs its stand-in's steps itself, and explain says so, as the generator does (#585).
#[test]
fn explain_follows_the_planner_for_a_job_it_leaves_out() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config(
            "",
            &format!(
                "{INPUTS}        github:\n          runs-on: \"${{{{ fromJSON('[\\\"self-hosted\\\"]') }}}}\"\n{STAND_IN}"
            ),
        ),
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "lint", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let json: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["stand_in"], "lint", "{json}");
    let generated = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    assert!(generated.status.success(), "{generated:?}");
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(!workflow.contains("cigen_skipped_lint:"), "{workflow}");
}
