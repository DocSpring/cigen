//! The rust module's cache on each provider.
use super::{project, rust};
use crate::schema::Step;

const EVENTS: &str = "(github.event_name == 'push' || github.event_name == 'pull_request' || github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || github.event_name == 'schedule')";

fn save_if(params: &str) -> String {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    let github = rust(params, &dir).unwrap().expand("github").unwrap();
    let Step::Uses(step) = &github.before[1] else {
        panic!("expected rust-cache, got {:?}", github.before[1]);
    };
    step.with["save-if"].as_str().unwrap().to_string()
}

#[test]
fn unset_saves_only_on_the_default_branch() {
    assert_eq!(
        save_if("{}"),
        format!(
            "${{{{ (github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {EVENTS} }}}}"
        )
    );
}

#[test]
fn a_set_branch_is_compared_literally() {
    assert_eq!(
        save_if("save_branch: main"),
        format!("${{{{ github.ref == 'refs/heads/main' && {EVENTS} }}}}")
    );
    assert_eq!(
        save_if("save_branch: release/1"),
        format!("${{{{ github.ref == 'refs/heads/release/1' && {EVENTS} }}}}")
    );
}

#[test]
fn every_branch_saves_under_a_trusted_trigger() {
    assert_eq!(save_if("save_branch: '*'"), format!("${{{{ {EVENTS} }}}}"));
}

#[test]
fn every_branch_is_refused_on_circleci() {
    let dir = project(&["Cargo.toml", "Cargo.lock"]);
    let module = rust("save_branch: '*'", &dir).unwrap();
    let error = module.expand("circleci").unwrap_err().to_string();
    assert!(
        error.contains("`save_branch: \"*\"` is for GitHub Actions"),
        "{error}"
    );
    // Set to a branch, CircleCI keys the cache on the lockfile as before.
    let module = rust("save_branch: trunk", &dir).unwrap();
    assert!(module.expand("circleci").is_ok());
}

#[test]
fn circleci_caches_by_toolchain_and_lockfile() {
    let dir = project(&["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]);
    let circleci = rust("{}", &dir).unwrap().expand("circleci").unwrap();
    let key =
        r#"cargo-v2-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-{{ checksum "Cargo.lock" }}"#;
    match &circleci.before[1] {
        Step::RestoreCache { restore_cache } => {
            assert_eq!(
                restore_cache.keys,
                vec![
                    key,
                    r#"cargo-v2-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-"#
                ]
            );
        }
        other => panic!("expected restore_cache, got {other:?}"),
    }
    // The Cargo book's list from `~/.cargo`, and `target/` pruned just before the save.
    match &circleci.after[1] {
        Step::SaveCache { save_cache } => {
            assert_eq!(save_cache.key.as_deref(), Some(key));
            assert_eq!(
                save_cache.paths,
                [
                    "~/.cargo/registry/index",
                    "~/.cargo/registry/cache",
                    "~/.cargo/git/db",
                    "target"
                ]
            );
        }
        other => panic!("expected save_cache, got {other:?}"),
    }
    let Step::Run(prune) = &circleci.after[0] else {
        panic!("expected the prune, got {:?}", circleci.after[0]);
    };
    assert_eq!(prune.name.as_deref(), Some("Prune cargo cache"));
    let Step::Run(incremental) = &circleci.before[2] else {
        panic!(
            "expected the incremental step, got {:?}",
            circleci.before[2]
        );
    };
    assert_eq!(
        incremental.name.as_deref(),
        Some("Turn off incremental compilation")
    );
}

#[test]
fn without_a_lockfile_the_cache_is_keyed_by_cargo_toml() {
    let dir = project(&["Cargo.toml"]);
    let circleci = rust("{}", &dir).unwrap().expand("circleci").unwrap();
    let Step::SaveCache { save_cache } = &circleci.after[1] else {
        panic!("expected save_cache");
    };
    assert_eq!(
        save_cache.key.as_deref(),
        Some(r#"cargo-v2-{{ arch }}-stable-{{ checksum "Cargo.toml" }}"#)
    );
}

#[test]
fn cache_false_only_installs() {
    let dir = project(&["Cargo.toml"]);
    for provider in ["github", "circleci"] {
        let expansion = rust("cache: false", &dir)
            .unwrap()
            .expand(provider)
            .unwrap();
        assert_eq!(expansion.before.len(), 1);
        assert!(expansion.after.is_empty());
    }
}
