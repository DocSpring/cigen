//! What a stand-in (`when_skipped:`, #545) may read, whatever the case and wherever it's written:
//! its steps, the commands they call, and the job keys it takes from its job (#585).

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// `lint` in a GitHub `skip: planner` workflow, with `extra` under it, and `commands`.
fn config(extra: &str, commands: &str) -> String {
    format!(
        "provider: github\n{commands}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         lint:\n        inputs: ['src/**']\n{extra}        steps:\n          - run: make lint\n"
    )
}

fn stand_in(steps: &str) -> String {
    format!("        when_skipped:\n          steps:\n{steps}")
}

/// The messages of `config`'s `invalid_when_skipped` errors.
fn refusals(config: &str) -> Vec<String> {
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
        .map(|error| error["message"].as_str().unwrap().to_string())
        .collect()
}

fn refused(config: &str, text: &str) {
    let errors = refusals(config);
    assert!(
        errors.len() == 1 && errors[0].contains(text),
        "expected one refusal saying {text:?}:\n{config}\n{errors:#?}"
    );
}

#[test]
fn needs_in_any_case_is_refused() {
    for read in [
        "${{ NEEDS.build.result }}",
        "${{ toJson(needs) }}",
        "${{ Needs['build'] }}",
    ] {
        refused(
            &config(
                &stand_in(&format!("            - run: echo \"{read}\"\n")),
                "",
            ),
            "reads the `needs` context",
        );
    }
}

#[test]
fn needs_in_the_jobs_own_env_or_if_is_refused() {
    let echo = stand_in("            - run: echo skipped\n");
    for extra in [
        "        env: { VERSION: '${{ needs.build.outputs.version }}' }\n".to_string(),
        "        github:\n          if: needs.build.result == 'success'\n".to_string(),
        "        github:\n          environment: '${{ needs.build.outputs.env }}'\n".to_string(),
    ] {
        refused(
            &config(&format!("{extra}{echo}"), ""),
            "reads the `needs` context",
        );
    }
}

#[test]
fn needs_in_a_called_command_is_refused() {
    let commands =
        "commands:\n  report:\n    steps:\n      - run: echo ${{ needs.build.result }}\n";
    refused(
        &config(&stand_in("            - report\n"), commands),
        "reads the `needs` context",
    );
}

/// A called command's parameter default is filled in where the call gives no value.
#[test]
fn needs_in_a_called_commands_parameter_default_is_refused() {
    let commands = "commands:\n  report:\n    parameters:\n      result: { type: string, default: '${{ needs.setup.outputs.r }}' }\n    steps:\n      - run: echo << parameters.result >>\n";
    refused(
        &config(&stand_in("            - report\n"), commands),
        "reads the `needs` context",
    );
}

#[test]
fn a_script_that_names_a_needs_file_is_accepted() {
    assert_eq!(
        refusals(&config(&stand_in("            - run: cat needs.txt\n"), "")),
        Vec::<String>::new()
    );
}

#[test]
fn the_jobs_own_steps_are_refused_and_the_stand_ins_accepted() {
    refused(
        &config(
            &stand_in("            - run: echo ${{ steps.Build.outputs.version }}\n"),
            "",
        ),
        "reads `steps.build`",
    );
    let own = "            - { id: report, run: echo hi }\n            - run: echo ${{ steps.report.outcome }}\n";
    assert_eq!(refusals(&config(&stand_in(own), "")), Vec::<String>::new());
}

#[test]
fn downloads_in_any_spelling_are_refused() {
    for step in [
        "            - uses: actions/Download-Artifact@v4\n",
        "            - run: gh run download 1 -n dist\n",
    ] {
        refused(&config(&stand_in(step), ""), "downloads artifacts");
    }
    let commands = "commands:\n  fetch:\n    steps:\n      - uses: actions/download-artifact@v4\n";
    refused(
        &config(&stand_in("            - fetch\n"), commands),
        "downloads artifacts",
    );
}

#[test]
fn a_local_action_is_refused() {
    refused(
        &config(
            &stand_in("            - uses: ./.github/actions/report\n"),
            "",
        ),
        "uses a local action",
    );
}

/// The step checks hold for a stand-in's steps as for the job's own (#585): a stand-in uploads no
/// artifact under a name cigen reserves, and sets no step `always_run`.
#[test]
fn the_step_checks_cover_the_stand_in() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config(
            &stand_in(
                "            - uses: actions/Upload-Artifact@v4\n              with: { name: cigen-passes-main, path: x }\n            - run: { command: echo hi, always_run: true }\n",
            ),
            "",
        ),
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"].as_array().cloned().unwrap_or_default();
    let at = |code: &str| {
        errors
            .iter()
            .find(|error| error["code"] == code)
            .map(|error| error["path"].clone())
            .unwrap_or_else(|| panic!("no {code}: {errors:#?}"))
    };
    assert_eq!(
        at("invalid_artifacts"),
        serde_json::json!([
            "workflows",
            "ci",
            "jobs",
            "lint",
            "when_skipped",
            "steps",
            "0",
            "with",
            "name"
        ])
    );
    assert_eq!(
        at("misplaced_always_run"),
        serde_json::json!([
            "workflows",
            "ci",
            "jobs",
            "lint",
            "when_skipped",
            "steps",
            "1",
            "always_run"
        ])
    );
}
