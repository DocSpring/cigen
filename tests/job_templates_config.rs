//! The checks on job templates and `extends:`: each problem is an `invalid_template` error that
//! says what to change, and a template no job extends is a warning.

mod support;

use support::fixture_repo::FixtureRepo;

fn config(templates: &str, job: &str) -> String {
    format!(
        "provider: github\ntemplates:\n{templates}workflows:\n  ci:\n    jobs:\n      test:\n{job}        \
         image: rust:latest\n        steps:\n          - run: make\n"
    )
}

/// The `(code, message)` of each error `cigen validate` reports.
fn errors(config: &str) -> Vec<(String, String)> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            (
                error["code"].as_str().unwrap().to_string(),
                error["message"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// Each error's `(message, suggestion)` from `cigen validate` in `repo`.
fn validate_json(repo: &FixtureRepo) -> Vec<(String, String)> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            (
                error["message"].as_str().unwrap_or_default().to_string(),
                error["suggestion"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

/// [`validate_json`] for a `cigen.yml`.
fn errors_with_help(config: &str) -> Vec<(String, String)> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    validate_json(&repo)
}

fn refused(config: &str, expected: &str) {
    let found = errors(config);
    assert!(
        found
            .iter()
            .any(|(code, message)| code == "invalid_template" && message.contains(expected)),
        "expected an invalid_template error containing {expected:?}: {found:?}"
    );
}

#[test]
fn a_template_cant_hold_a_job_only_key() {
    for key in [
        "needs: [build]",
        "matrix: { os: [a, b] }",
        "steps: [{ run: make }]",
    ] {
        let name = key.split(':').next().unwrap();
        refused(
            &config(
                &format!("  base: {{ image: x, {key} }}\n"),
                "        extends: base\n",
            ),
            &format!("template `base` has `{name}`: it stays in each job"),
        );
    }
    refused(
        &config(
            "  base: { image: x }\n  more: { extends: base, image: y }\n",
            "        extends: more\n",
        ),
        "templates don't extend templates",
    );
}

#[test]
fn a_template_needs_settings_it_can_share() {
    refused(
        &config("  base: {}\n", "        extends: base\n"),
        "template `base` is empty",
    );
    refused(
        &config("  base: { imgae: x }\n", "        extends: base\n"),
        "template `base` has `imgae`, which isn't a job setting a template can share",
    );
    // A value a job couldn't take is reported at the template.
    let found = errors(&config(
        "  base: { always_run: maybe }\n",
        "        extends: base\n",
    ));
    assert!(
        found
            .iter()
            .any(|(code, message)| code == "invalid_template"
                && message.contains("template `base`'s `always_run`")),
        "{found:?}"
    );
}

#[test]
fn extends_names_defined_templates_once() {
    let base = "  base: { image: x }\n";
    refused(
        &config(base, "        extends: [base, other]\n"),
        "names template `other`, which isn't defined",
    );
    refused(
        &config(base, "        extends: []\n"),
        "`extends: []` names no template",
    );
    refused(
        &config(base, "        extends: [base, base]\n"),
        "names template `base` twice",
    );
}

/// `modules` and `artifacts` can't be merged (order and entries both matter): set in a template
/// and in the job, or in two templates, is an error.
#[test]
fn a_list_that_cant_be_merged_is_set_in_one_place() {
    refused(
        &config(
            "  base: { modules: [rust] }\n",
            "        extends: base\n        modules: [node]\n",
        ),
        "`modules` is set by template base and by the job",
    );
}

#[test]
fn a_template_no_job_extends_is_a_warning() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config(
            "  base: { image: x }\n  unused: { image: y }\n",
            "        extends: base\n",
        ),
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{report}");
    assert_eq!(warnings[0]["code"], "unused_template");
    assert!(
        warnings[0]["message"]
            .as_str()
            .unwrap()
            .contains("template `unused` isn't extended by any job"),
        "{report}"
    );
}

/// A service or input group a template names but the config doesn't define is reported at the
/// template, in its own file, so the fix isn't hunted for in the job.
#[test]
fn a_bad_reference_from_a_template_names_the_template_and_its_file() {
    for (setting, expected) in [
        (
            "services: [nope]",
            "template `base` (extended by job `test`) names service `nope`",
        ),
        (
            "inputs: ['@nope']",
            "template `base` (extended by job `test`) uses `@nope`",
        ),
    ] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write(".cigen/templates/base.yml", &format!("{setting}\n"))
            .write(
                ".cigen/workflows/ci/jobs/test.yml",
                "extends: base\nimage: rust:latest\nsteps:\n  - run: make\n",
            );
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["validate"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success(), "{text}");
        assert!(text.contains(expected), "{text}");
        assert!(
            text.contains(".cigen/templates/base.yml (at templates.base."),
            "{text}"
        );
    }
}

/// An entry left empty in `github`, `circleci` or `checkout` is refused, in a job (with
/// templates or without) and in a template, as an empty `env` entry is: it would replace a
/// template's value with nothing, or fail to generate (`if:`).
#[test]
fn an_empty_entry_in_a_passed_on_map_is_refused() {
    for (templates, job, expected) in [
        (
            "  base: { github: { timeout-minutes: 10 } }\n",
            "        extends: base\n        github: { timeout-minutes: }\n",
            "`github.timeout-minutes` is empty",
        ),
        (
            "  base: { checkout: { fetch-depth: 0 } }\n",
            "        extends: base\n        checkout: { fetch-depth: }\n",
            "`checkout.fetch-depth` is empty",
        ),
        (
            "  base: { image: x }\n",
            "        extends: base\n        github: { if: }\n",
            "`github.if` is empty",
        ),
    ] {
        let found = errors(&config(templates, job));
        assert!(
            found
                .iter()
                .any(|(code, message)| code == "invalid_value" && message.contains(expected)),
            "{expected}: {found:?}"
        );
    }
    // A job without templates.
    let found = errors(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        github: { if: }\n        steps:\n          - run: make\n",
    );
    assert!(
        found
            .iter()
            .any(|(_, message)| message.contains("`github.if` is empty")),
        "{found:?}"
    );
    refused(
        &config(
            "  base: { circleci: { resource_class: } }\n",
            "        extends: base\n",
        ),
        "`circleci.resource_class` is empty",
    );
}

/// The help for an undefined template names where to define it in the project's layout, and a
/// template refused for its own errors isn't called undefined.
#[test]
fn an_undefined_template_gets_help_for_the_layout_in_use() {
    let help = |found: &[(String, String)]| format!("{found:?}");
    let single =
        errors_with_help(&config("", "        extends: base\n").replace("templates:\n", ""));
    assert!(
        help(&single).contains("Define it under the top-level `templates:`."),
        "{}",
        help(&single)
    );
    assert!(
        !help(&single).contains(".cigen/templates"),
        "{}",
        help(&single)
    );

    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n").write(
        ".cigen/workflows/ci/jobs/test.yml",
        "extends: base\nimage: rust:latest\nsteps:\n  - run: make\n",
    );
    let split = validate_json(&repo);
    assert!(
        help(&split).contains("Define it in `.cigen/templates/base.yml`."),
        "{}",
        help(&split)
    );

    let refused_template = errors_with_help(&config("  base: {}\n", "        extends: base\n"));
    let text = help(&refused_template);
    assert!(
        text.contains("which has errors (reported where it's defined)"),
        "{text}"
    );
    assert!(!text.contains("Define it"), "{text}");
}

/// The template schema refuses what the loader refuses: a null `image`, `runner_platform` or
/// `always_run`.
#[test]
fn the_template_schema_refuses_null_values() {
    let schemas = cigen::schema::json::schemas();
    let schema: serde_json::Value = serde_json::from_str(&schemas["template.schema.json"]).unwrap();
    for key in ["image", "runner_platform", "always_run"] {
        let property = &schema["properties"][key];
        assert!(property.is_object(), "{key}: {schema}");
        assert!(!property.to_string().contains("null"), "{key}: {property}");
    }
}
