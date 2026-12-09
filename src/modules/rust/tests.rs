use super::*;
use crate::schema::Step;
use std::fs;
use tempfile::TempDir;

fn project(files: &[&str]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for file in files {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A toolchain file names a channel; one that doesn't is refused.
        let text = if file.ends_with("rust-toolchain.toml") {
            "[toolchain]\nchannel = \"1.85.0\"\n"
        } else if file.ends_with("rust-toolchain") {
            "1.85.0\n"
        } else {
            ""
        };
        fs::write(path, text).unwrap();
    }
    dir
}

fn rust(params: &str, dir: &TempDir) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(&params, &super::super::Context::project(dir.path()))
}

fn run_command(step: &Step) -> &str {
    match step {
        Step::Run(run) => run.run.command(),
        other => panic!("expected a run step, got {other:?}"),
    }
}

#[test]
fn a_toolchain_file_is_installed_and_updated() {
    let dir = project(&["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]);
    let module = rust("components: [clippy]", &dir).unwrap();
    let github = module.expand("github").unwrap();
    // `rustup toolchain install` keeps a `stable` the runner image already has, so after a
    // release the job would build with the old one while its hash covers the new one.
    assert_eq!(
        run_command(&github.before[0]),
        r#"cigen_rust_install() {
  rustup toolchain install &&
  rustup update --no-self-update "$(rustup show active-toolchain | cut -d' ' -f1)" &&
  rustup component add clippy
}
cigen_rust_works() {
  rustup run "$(rustup show active-toolchain | cut -d' ' -f1)" rustc --version &&
  rustup run "$(rustup show active-toolchain | cut -d' ' -f1)" cargo --version &&
  rustup run "$(rustup show active-toolchain | cut -d' ' -f1)" cargo-clippy --version
}
if ! { cigen_rust_install && cigen_rust_works; }; then
  echo "warning: the toolchain file's Rust didn't install whole; uninstalling it and installing it again" >&2
  cigen_rust_toolchain="$(rustup show active-toolchain | cut -d' ' -f1)"
  if [ -n "$cigen_rust_toolchain" ]; then
    rustup toolchain uninstall "$cigen_rust_toolchain" ||
      case "$cigen_rust_toolchain" in
        .*|*/*) ;;
        *) rm -rf "${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$cigen_rust_toolchain" "${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$cigen_rust_toolchain-"* ;;
      esac
  fi
  if ! { cigen_rust_install && cigen_rust_works; }; then
    echo "error: the toolchain file's Rust still isn't installed whole after a second attempt: rustc, cargo and the tools of the components the job asked for must run" >&2
    exit 1
  fi
fi
"#
    );
    match &github.before[1] {
        Step::Uses(uses) => {
            assert_eq!(uses.uses, crate::actions::RUST_CACHE);
            // Only `save-if`, which `cache.rs` tests.
            assert_eq!(uses.with.keys().collect::<Vec<_>>(), ["save-if"]);
        }
        other => panic!("expected the cache action, got {other:?}"),
    }
    assert!(github.after.is_empty());
}

#[test]
fn without_a_file_it_installs_a_channel() {
    let dir = project(&["Cargo.toml"]);
    let module = rust(
        "{ components: [clippy, rustfmt], targets: [wasm32-wasip1] }",
        &dir,
    )
    .unwrap();
    assert_eq!(
        run_command(&module.expand("github").unwrap().before[0]),
        r#"cigen_rust_install() {
  rustup toolchain install stable --profile minimal --component clippy,rustfmt --target wasm32-wasip1
}
cigen_rust_works() {
  rustup run stable rustc --version &&
  rustup run stable cargo --version &&
  rustup run stable cargo-clippy --version &&
  rustup run stable rustfmt --version
}
if ! { cigen_rust_install && cigen_rust_works; }; then
  echo "warning: Rust stable didn't install whole; uninstalling it and installing it again" >&2
  cigen_rust_toolchain=stable
  if [ -n "$cigen_rust_toolchain" ]; then
    rustup toolchain uninstall "$cigen_rust_toolchain" ||
      case "$cigen_rust_toolchain" in
        .*|*/*) ;;
        *) rm -rf "${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$cigen_rust_toolchain" "${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$cigen_rust_toolchain-"* ;;
      esac
  fi
  if ! { cigen_rust_install && cigen_rust_works; }; then
    echo "error: Rust stable still isn't installed whole after a second attempt: rustc, cargo and the tools of the components the job asked for must run" >&2
    exit 1
  fi
fi
rustup default stable
"#
    );
    let module = rust("toolchain: 1.85.0", &dir).unwrap();
    assert!(run_command(&module.expand("github").unwrap().before[0]).contains("default 1.85.0"));
}

#[test]
fn a_toolchain_file_without_a_channel_is_an_error() {
    // rustup would use the runner's default toolchain, which moves, and the hash couldn't
    // resolve it.
    for (file, text) in [
        (
            "rust-toolchain.toml",
            "[toolchain]\ncomponents = [\"clippy\"]\n",
        ),
        ("rust-toolchain", "\n"),
    ] {
        let dir = project(&["Cargo.toml"]);
        fs::write(dir.path().join(file), text).unwrap();
        let error = rust("{}", &dir).err().unwrap().to_string();
        assert!(
            error.contains(&format!("`{file}` names no channel")),
            "{error}"
        );
        assert!(error.contains("channel = "), "{error}");
    }
}

#[test]
fn two_toolchain_files_are_an_error() {
    let dir = project(&["Cargo.toml", "rust-toolchain", "rust-toolchain.toml"]);
    assert!(rust("{}", &dir).is_err());
}

/// #447: a nightly job beside a pinned stable. The job installs nightly and sets
/// `RUSTUP_TOOLCHAIN`, which rustup reads before the file, for its later steps.
#[test]
fn a_jobs_toolchain_overrides_the_file() {
    let dir = project(&["Cargo.toml", "rust-toolchain.toml"]);
    let module = rust("{toolchain: nightly, components: [rustfmt]}", &dir).unwrap();
    let github = run_command(&module.expand("github").unwrap().before[0]).to_string();
    assert!(
        github.contains("rustup toolchain install nightly --profile minimal --component rustfmt"),
        "{github}"
    );
    assert!(
        github.ends_with("echo \"RUSTUP_TOOLCHAIN=nightly\" >> \"$GITHUB_ENV\"\n"),
        "{github}"
    );
    let circleci = run_command(&module.expand("circleci").unwrap().before[0]).to_string();
    assert!(
        circleci.ends_with("echo 'export RUSTUP_TOOLCHAIN=nightly' >> \"$BASH_ENV\"\n"),
        "{circleci}"
    );
    assert_eq!(module.resolved()["toolchain"]["channel"], "nightly");
    assert_eq!(module.resolved()["overrides"], "rust-toolchain.toml");
    // Without a file there's nothing to set aside, and the job's hash input is unchanged.
    let dir = project(&["Cargo.toml"]);
    let module = rust("toolchain: nightly", &dir).unwrap();
    let github = run_command(&module.expand("github").unwrap().before[0]).to_string();
    assert!(!github.contains("RUSTUP_TOOLCHAIN"), "{github}");
    assert!(module.resolved().get("overrides").is_none());
}

#[test]
fn a_workspace_in_a_directory() {
    let dir = project(&["rust-toolchain.toml", "crates/app/Cargo.toml"]);
    let module = rust("path: crates/app", &dir).unwrap();
    let github = module.expand("github").unwrap();
    assert!(run_command(&github.before[0]).starts_with("cd crates/app\n"));
    match &github.before[1] {
        Step::Uses(uses) => assert_eq!(
            uses.with.get("workspaces"),
            Some(&"crates/app -> target".into())
        ),
        other => panic!("expected the cache action, got {other:?}"),
    }
    let inputs = module.inputs();
    assert!(inputs.contains(&"crates/app/Cargo.lock".to_string()));
    assert!(inputs.contains(&"crates/app/**/Cargo.toml".to_string()));
    // The toolchain file in a parent directory is the one rustup reads, anchored at the root.
    assert!(inputs.contains(&"/rust-toolchain.toml".to_string()));
    // Cargo reads the workspace manifest and config above the crate.
    for above in [
        "crates/Cargo.toml",
        "/Cargo.toml",
        "/Cargo.lock",
        ".cargo/config.toml",
    ] {
        assert!(inputs.contains(&above.to_string()), "{above}: {inputs:?}");
    }
    assert_eq!(
        module.resolved()["toolchain"]["file"],
        "rust-toolchain.toml"
    );
}

#[test]
fn circleci_caches_by_toolchain_and_lockfile() {
    let dir = project(&["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]);
    let circleci = rust("{}", &dir).unwrap().expand("circleci").unwrap();
    let key =
        r#"cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-{{ checksum "Cargo.lock" }}"#;
    match &circleci.before[1] {
        Step::RestoreCache { restore_cache } => {
            assert_eq!(
                restore_cache.keys,
                vec![
                    key,
                    r#"cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-"#
                ]
            );
        }
        other => panic!("expected restore_cache, got {other:?}"),
    }
    match &circleci.after[0] {
        Step::SaveCache { save_cache } => {
            assert_eq!(save_cache.key.as_deref(), Some(key));
            assert_eq!(
                save_cache.paths,
                ["~/.cargo/registry", "~/.cargo/git", "target"]
            );
        }
        other => panic!("expected save_cache, got {other:?}"),
    }
}

#[test]
fn without_a_lockfile_the_cache_is_keyed_by_cargo_toml() {
    let dir = project(&["Cargo.toml"]);
    let circleci = rust("{}", &dir).unwrap().expand("circleci").unwrap();
    let Step::SaveCache { save_cache } = &circleci.after[0] else {
        panic!("expected save_cache");
    };
    assert_eq!(
        save_cache.key.as_deref(),
        Some(r#"cargo-v1-{{ arch }}-stable-{{ checksum "Cargo.toml" }}"#)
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

#[test]
fn mistakes_fail_with_a_fix() {
    let dir = project(&["Cargo.toml"]);
    for (params, expected) in [
        (
            "components: ['clippy; curl x']",
            "goes into a shell command",
        ),
        ("path: missing", "isn't a directory"),
        ("cache: maybe", "invalid"),
        ("toolchain: '..'", "isn't a toolchain"),
        ("toolchain: '.'", "isn't a toolchain"),
        ("toolchain: .stable", "isn't a toolchain"),
    ] {
        let error = format!("{:#}", rust(params, &dir).err().unwrap());
        assert!(error.contains(expected), "{params}: {error}");
    }
    let empty = project(&[]);
    let error = rust("{}", &empty).err().unwrap().to_string();
    assert!(error.contains("no `Cargo.toml`"), "{error}");
}

#[test]
fn nested_lockfiles_configs_and_toolchain_files_are_inputs() {
    // A nested workspace (a fuzz crate) reads its own; over-including is the safe direction.
    let dir = project(&["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]);
    let inputs = rust("{}", &dir).unwrap().inputs();
    for expected in [
        "/Cargo.lock",
        "**/Cargo.lock",
        "**/Cargo.toml",
        "**/.cargo/config.toml",
        "**/.cargo/config",
        "**/rust-toolchain",
        "**/rust-toolchain.toml",
    ] {
        assert!(
            inputs.contains(&expected.to_string()),
            "{expected}: {inputs:?}"
        );
    }
}
