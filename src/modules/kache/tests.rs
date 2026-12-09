use super::*;
use crate::modules::Context;
use crate::schema::Step;
use serde_yaml::Value;
use std::path::Path;

fn kache(params: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(&params, &Context::project(Path::new(".")))
}

fn step<'a>(steps: &'a [Step], name: &str) -> &'a Step {
    steps
        .iter()
        .find(|step| match step {
            Step::Run(run) => run.name.as_deref() == Some(name),
            Step::Uses(uses) => uses.name.as_deref() == Some(name),
            Step::RestoreCache { restore_cache } => restore_cache.name.as_deref() == Some(name),
            Step::SaveCache { save_cache } => save_cache.name.as_deref() == Some(name),
            Step::Custom(_) | Step::Modules { .. } => false,
        })
        .unwrap_or_else(|| panic!("no step `{name}`"))
}

fn command(step: &Step) -> String {
    let Step::Run(run) = step else {
        panic!("expected a run step")
    };
    run.run.command().to_string()
}

/// The triggers that run their own ref's code (`crate::github_events`).
const TRUSTED: &str = "(github.event_name == 'push' || github.event_name == 'pull_request' || github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || github.event_name == 'schedule')";

#[test]
fn github_pins_the_action_and_the_version_and_saves_only_on_the_save_branch() {
    let expansion = kache("{}").unwrap().expand("github").unwrap();
    let Step::Uses(setup) = step(&expansion.before, "Set up kache") else {
        panic!("expected the action")
    };
    assert_eq!(
        setup.uses,
        "kunobi-ninja/kache-action@061011817fd04b0e460f79d6bb3c115b1fc8f029"
    );
    assert_eq!(setup.with["version"], Value::from(VERSION));
    assert_eq!(
        setup.with["save-cache"],
        Value::from(format!(
            "${{{{ (github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {TRUSTED} }}}}"
        ))
    );
    assert_eq!(setup.with["cache-key-prefix"], Value::from("kache-test"));
    assert_eq!(setup.with["pr-comment"], Value::from("false"));
    assert_eq!(setup.extra["continue-on-error"], Value::from(true));
    assert_eq!(setup.extra["id"], Value::from("kache"));

    let Step::Run(fallback) = step(&expansion.before, "Compile without kache") else {
        panic!("expected a run step")
    };
    assert_eq!(
        fallback.condition.as_deref(),
        Some("steps.kache.outcome == 'failure'")
    );
    assert!(
        fallback
            .run
            .command()
            .contains("echo \"RUSTC_WRAPPER=\" >> \"$GITHUB_ENV\"")
    );
    assert!(
        command(step(&expansion.before, "Configure kache"))
            .contains("KACHE_ADAPTIVE_INCREMENTAL=0")
    );
    assert!(expansion.after.is_empty());

    let other = kache("{ version: '2.4.0', save_branch: release/1 }")
        .unwrap()
        .expand("github")
        .unwrap();
    let Step::Uses(setup) = step(&other.before, "Set up kache") else {
        panic!("expected the action")
    };
    assert_eq!(setup.with["version"], Value::from("2.4.0"));
    assert_eq!(
        setup.with["save-cache"],
        Value::from(format!(
            "${{{{ github.ref == 'refs/heads/release/1' && {TRUSTED} }}}}"
        ))
    );
}

#[test]
fn circleci_restores_only_the_save_branchs_store_and_sets_the_wrapper_after_the_checksum() {
    let expansion = kache("{}").unwrap().expand("circleci").unwrap();
    let Step::RestoreCache { restore_cache } = step(&expansion.before, "Restore the kache store")
    else {
        panic!("expected restore_cache")
    };
    assert_eq!(
        restore_cache.keys,
        [format!("kache-v1-{{{{ arch }}}}-test-{VERSION}-main~")]
    );

    let install = command(step(&expansion.before, "Set up kache"));
    assert!(
        install.contains(&format!("/releases/download/v{VERSION}/$archive")),
        "{install}"
    );
    let checksum = install.find("doesn't match its checksum").unwrap();
    let wrapper = install.find("export RUSTC_WRAPPER").unwrap();
    assert!(
        checksum < wrapper,
        "the wrapper is set only after the checksum"
    );
    assert!(
        install.contains("if install_kache; then"),
        "a failed install leaves Cargo without a wrapper: {install}"
    );
    assert!(
        !install.contains("<<"),
        "CircleCI reads `<<` as a parameter"
    );

    let stop = command(step(&expansion.after, "Stop kache"));
    assert!(stop.contains("daemon stop || true"), "{stop}");
    assert!(
        stop.contains(
            "if [ \"${CIRCLE_BRANCH:-}\" != \"main\" ]; then\n  rm -rf \"$HOME/.cache/kache\""
        ),
        "{stop}"
    );
    assert!(!stop.contains("pipeline."), "no pipeline values: {stop}");
    let Step::SaveCache { save_cache } = step(&expansion.after, "Save the kache store") else {
        panic!("expected save_cache")
    };
    assert_eq!(
        save_cache.key.as_deref(),
        Some(
            format!("kache-v1-{{{{ arch }}}}-test-{VERSION}-{{{{ .Branch }}}}~{{{{ .Revision }}}}")
                .as_str()
        )
    );
    assert_eq!(save_cache.paths, ["~/.cache/kache"]);
}

#[test]
fn the_hash_covers_the_version_and_every_kache_toml() {
    let module = kache("{}").unwrap();
    assert_eq!(module.resolved()["version"], VERSION);
    assert_eq!(module.inputs(), [".kache.toml", "**/.kache.toml"]);
    let pinned = serde_json::to_string(&module.expand("github").unwrap()).unwrap();
    let other = serde_json::to_string(
        &kache("{ version: '2.4.0' }")
            .unwrap()
            .expand("github")
            .unwrap(),
    )
    .unwrap();
    assert_ne!(pinned, other, "a version change changes the expansion");
}

#[test]
fn bad_parameters_are_errors_with_a_fix() {
    for (params, expected) in [
        (
            "{ version: latest }",
            "`version: latest` isn't a kache release; use one such as",
        ),
        (
            "{ version: 'v2.5.0' }",
            "`version: v2.5.0` isn't a kache release",
        ),
        ("{ version: '2.5' }", "`version: 2.5` isn't a kache release"),
        ("{ save_branch: 'main; rm' }", "save_branch"),
        ("{ remote: s3 }", "expected struct Remote"),
        ("{ s3: {} }", "unknown key `s3`"),
    ] {
        let error = format!("{:#}", kache(params).err().expect("an error"));
        assert!(error.contains(expected), "{params}: {error}");
    }
}

/// The default version's archives are checked against checksums the module pins, never against
/// the `.sha256` from the same release; another version can only use the release's own.
#[test]
fn the_default_version_is_checked_against_pinned_checksums() {
    let checksums = super::circleci::CHECKSUMS
        .iter()
        .find(|(release, _)| *release == VERSION)
        .map(|(_, checksums)| *checksums)
        .expect("the default version has pinned checksums");
    let install = command(step(
        &kache("{}").unwrap().expand("circleci").unwrap().before,
        "Set up kache",
    ));
    for (target, sha) in checksums {
        assert_eq!(sha.len(), 64, "{target}");
        assert!(
            install.contains(&format!("target={target}; expected={sha} ;;")),
            "{target}\n{install}"
        );
    }
    assert_eq!(checksums.len(), 4, "every target the script knows");
    assert!(!install.contains(".sha256"), "{install}");

    let other = command(step(
        &kache("{ version: '2.4.0' }")
            .unwrap()
            .expand("circleci")
            .unwrap()
            .before,
        "Set up kache",
    ));
    assert!(other.contains("\"$url.sha256\""), "{other}");
    assert!(!other.contains("; expected="), "{other}");
}
