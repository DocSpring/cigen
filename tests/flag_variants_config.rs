//! The config rules for variant flags (`values`, read as `${{ flags.<name> }}`): two plain
//! values, a default among them, no `effect`, `forks` or `run_if_flag`, and reads only of a
//! variant that `flags` defines.

mod support;

use support::fixture_repo::FixtureRepo;

fn refused(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    repo.try_generate()
        .expect_err("the config should be refused")
}

/// A config with flag `cloud` as given and a job whose command is `command`.
fn config(cloud: &str, command: &str) -> String {
    format!(
        "provider: circleci\nflags:\n  cloud: {cloud}\n  extra: {{ subject: '[extra]' }}\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        steps:\n          - run: '{command}'\n"
    )
}

const VARIANT: &str = "{ subject: '[cloud]', values: [home, cloud], default: home }";

#[test]
fn a_variant_takes_two_values_and_a_default_among_them() {
    let cases = [
        (
            "{ subject: '[c]', values: [home], default: home }",
            "needs exactly two different `values`",
        ),
        (
            "{ subject: '[c]', values: [a, b, c], default: a }",
            "needs exactly two different `values`",
        ),
        (
            "{ subject: '[c]', values: [a, a], default: a }",
            "needs exactly two different `values`",
        ),
        (
            "{ subject: '[c]', values: [home, cloud] }",
            "has `values` but no `default`",
        ),
        (
            "{ subject: '[c]', values: [home, cloud], default: eu }",
            "`default` `eu`, which isn't one of its `values`",
        ),
        (
            "{ subject: '[c]', default: home }",
            "has a `default` but no `values`",
        ),
        (
            "{ subject: '[c]', values: ['a b', c], default: c }",
            "`a b`, which isn't a plain word",
        ),
        (
            "{ subject: '[c]', values: ['$(id)', c], default: c }",
            "isn't a plain word",
        ),
    ];
    for (cloud, expected) in cases {
        let error = refused(&config(cloud, "make"));
        assert!(error.contains(expected), "{cloud}: {error}");
    }
}

#[test]
fn a_variant_only_picks_a_value() {
    let error = refused(&config(
        "{ subject: '[c]', values: [home, cloud], default: home, effect: rerun }",
        "make",
    ));
    assert!(error.contains("has `values` and an `effect`"), "{error}");
    let error = refused(&config(
        "{ subject: '[c]', values: [home, cloud], default: home, forks: true }",
        "make",
    ));
    assert!(
        error.contains("has `values`, so a fork's pull request can't set it"),
        "{error}"
    );
}

#[test]
fn run_if_flag_cant_name_a_variant() {
    let config = config(VARIANT, "make").replace(
        "        steps:",
        "        run_if_flag: cloud\n        steps:",
    );
    let error = refused(&config);
    assert!(
        error.contains("waits for flag `cloud`, which picks a value"),
        "{error}"
    );
}

#[test]
fn a_read_names_a_defined_variant() {
    let error = refused(&config(VARIANT, "deploy ${{ flags.eu }}"));
    assert!(
        error.contains("reads flag `eu`, which `flags` doesn't define"),
        "{error}"
    );
    assert!(error.contains("Variant flags: cloud."), "{error}");
    let error = refused(&config(VARIANT, "deploy ${{ flags.extra }}"));
    assert!(
        error.contains("reads flag `extra`, which has no `values`"),
        "{error}"
    );
    let error = refused(&config(VARIANT, "deploy ${{ flags }}"));
    assert!(error.contains("doesn't name one flag"), "{error}");
}

#[test]
fn a_read_becomes_the_pipeline_parameter_the_setup_job_sets() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config(VARIANT, "deploy ${{ flags.cloud }} ${{ github.sha }}"),
    )
    .generate();
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(
        main.contains("deploy << pipeline.parameters.cigen_flag_cloud >> ${{ github.sha }}"),
        "other expressions are left as written\n{main}"
    );
    let parsed: serde_yaml::Value = serde_yaml::from_str(&main).unwrap();
    let parameter = &parsed["parameters"]["cigen_flag_cloud"];
    assert_eq!(parameter["type"], "enum", "{main}");
    assert_eq!(
        parameter["enum"],
        serde_yaml::from_str::<serde_yaml::Value>("[home, cloud]").unwrap()
    );
    assert_eq!(parameter["default"], "home");
}

#[test]
fn a_parameter_of_the_same_name_is_an_error() {
    let config = config(VARIANT, "make").replace(
        "workflows:",
        "circleci:\n  parameters:\n    cigen_flag_cloud: { type: string, default: x }\nworkflows:",
    );
    let error = refused(&config);
    assert!(
        error.contains(
            "declares the pipeline parameter `cigen_flag_cloud`, and `parameters:` declares it too"
        ),
        "{error}"
    );
}
