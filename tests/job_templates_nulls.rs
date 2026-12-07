//! Empty and null values in jobs and templates, which the loader and the schemas refuse alike,
//! and the help for a template that isn't defined.

mod support;

use support::fixture_repo::FixtureRepo;
use support::templates::{config, errors, errors_with_help, refused, validate_json};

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
    let split = validate_json(&repo, &[]);
    assert!(
        help(&split).contains("Define it in `.cigen/templates/base.yml`."),
        "{}",
        help(&split)
    );

    // Any file name is a single file, and a split config is named after its directory.
    let repo = FixtureRepo::new();
    repo.write(
        "ci.yml",
        &config("", "        extends: base\n").replace("templates:\n", ""),
    );
    let named = help(&validate_json(&repo, &["--config", "ci.yml"]));
    assert!(named.contains("top-level `templates:`"), "{named}");
    assert!(!named.contains("templates/base.yml"), "{named}");
    let repo = FixtureRepo::new();
    repo.write("ci-config/config.yml", "provider: github\n")
        .write(
            "ci-config/workflows/ci/jobs/test.yml",
            "extends: base\nimage: rust:latest\nsteps:\n  - run: make\n",
        );
    let split = help(&validate_json(&repo, &["--config", "ci-config"]));
    assert!(
        split.contains("Define it in `ci-config/templates/base.yml`."),
        "{split}"
    );

    let refused_template = errors_with_help(&config("  base: {}\n", "        extends: base\n"));
    let text = help(&refused_template);
    assert!(
        text.contains("which has errors (reported where it's defined)"),
        "{text}"
    );
    assert!(!text.contains("Define it"), "{text}");
}

fn validator(name: &str) -> jsonschema::Validator {
    let schemas = cigen::schema::json::schemas();
    let schema: serde_json::Value = serde_json::from_str(&schemas[name]).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn yaml(text: &str) -> serde_json::Value {
    serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(text).unwrap()).unwrap()
}

/// The schemas take what the loader takes, both ways: an empty (null) value where the loader
/// refuses one, in a template and in a job, and a value it accepts.
#[test]
fn the_schemas_and_the_loader_agree_on_empty_values() {
    let template_schema = validator("template.schema.json");
    let config_schema = validator("cigen.schema.json");
    for (template, accepted) in [
        ("image: ~", false),
        ("runner_platform: ~", false),
        ("always_run: ~", false),
        ("skip: ~", false),
        ("github: { timeout-minutes: ~ }", false),
        ("circleci: { resource_class: ~ }", false),
        ("checkout: { fetch-depth: ~ }", false),
        ("github: { timeout-minutes: 10 }", true),
        ("skip: in_job", true),
        ("image: ubuntu-latest", true),
    ] {
        let config = config(
            &format!("  base: {{ {template} }}\n"),
            "        extends: base\n",
        );
        let loader = errors(&config).is_empty();
        assert_eq!(loader, accepted, "the loader, template `{template}`");
        let schema = template_schema.is_valid(&yaml(template));
        assert_eq!(schema, accepted, "template.schema.json, `{template}`");
        assert_eq!(
            config_schema.is_valid(&yaml(&config)),
            accepted,
            "cigen.schema.json, template `{template}`"
        );
    }
    // A job's own passed-on entries, without templates.
    for (job, accepted) in [
        ("        github: { if: ~ }\n", false),
        ("        checkout: { fetch-depth: ~ }\n", false),
        ("        github: { if: \"true\" }\n", true),
    ] {
        let config = config("", job).replace("templates:\n", "");
        assert_eq!(errors(&config).is_empty(), accepted, "the loader, `{job}`");
        assert_eq!(
            config_schema.is_valid(&yaml(&config)),
            accepted,
            "cigen.schema.json, `{job}`"
        );
    }
}

/// A job that extends a template can't clear one of its settings by leaving it empty: a bare
/// `skip:` would put the job back under the planner, and a later template's `skip: ~` too.
#[test]
fn an_empty_setting_cant_clear_a_templates() {
    let base = "  base: { skip: in_job, runner_platform: linux }\n";
    for job in ["        skip:\n", "        runner_platform: ~\n"] {
        let found = errors(&config(base, &format!("        extends: base\n{job}")));
        let key = job.trim().trim_end_matches([':', '~', ' ']);
        assert!(
            found.iter().any(|(code, message)| code == "invalid_value"
                && message.contains(&format!("`{key}` is empty"))),
            "{job}: {found:?}"
        );
    }
    refused(
        &config(
            &format!("{base}  later: {{ skip: ~ }}\n"),
            "        extends: [base, later]\n",
        ),
        "`skip` is empty",
    );
    // Without templates there's nothing to clear: an empty `skip` is no `skip`.
    let alone = config("", "        skip:\n").replace("templates:\n", "");
    assert!(errors(&alone).is_empty(), "{:?}", errors(&alone));
}

/// An empty entry is reported with the job's other problems, not instead of them.
#[test]
fn an_empty_entry_doesnt_hide_the_jobs_other_errors() {
    let found = errors(&config(
        "  base: { image: x }\n",
        "        extends: [base, missing]\n        github: { if: }\n",
    ));
    let messages: Vec<&str> = found.iter().map(|(_, message)| message.as_str()).collect();
    assert!(
        messages.iter().any(|m| m.contains("`github.if` is empty")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("`missing`")),
        "{messages:?}"
    );
}
