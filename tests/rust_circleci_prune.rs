//! The rust module's CircleCI cache prunes the workspace crates from `target/` before the save,
//! so a restored cache can't stand in for a workspace crate the commit changed. Cargo counts a
//! crate's build as fresh while its sources are older than the build: a source restored or
//! checked out with an earlier file time than a cached build would be built from the cache. The
//! prune takes that question away.

mod support;

use std::path::Path;
use std::process::Command;

use support::fixture_repo::FixtureRepo;

/// The generated CircleCI job's "Prune cargo cache" command.
fn prune_script() -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/rust:current\n        \
         inputs: ['src/**']\n        modules:\n          - rust: {}\n        steps:\n          - run: cargo test\n",
    )
    .write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
    .write("Cargo.lock", "version = 4\n")
    .write("src/main.rs", "fn main() {}\n")
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml"))
        .or_else(|_| std::fs::read_to_string(repo.path().join(".circleci/config.yml")))
        .unwrap();
    let config: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = config["jobs"]["test"]["steps"].as_sequence().unwrap();
    let prune = steps
        .iter()
        .find(|step| step["run"]["name"].as_str() == Some("Prune cargo cache"))
        .unwrap_or_else(|| panic!("no prune step in {text}"));
    let save = steps
        .iter()
        .position(|step| step.get("save_cache").is_some())
        .expect("a save");
    let at = steps.iter().position(|step| step == prune).unwrap();
    assert_eq!(at + 1, save, "the prune comes right before the save");
    prune["run"]["command"].as_str().unwrap().to_string()
}

/// Runs `command` with no stdin, killing it and failing the test after two minutes: a hang
/// fails fast rather than holding a CI runner until its own timeout.
fn bounded(mut command: Command) -> std::process::Output {
    use std::process::Stdio;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > std::time::Duration::from_secs(120) {
            child.kill().ok();
            let output = child.wait_with_output().unwrap();
            panic!("{command:?} ran for over 120 s: {output:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    child.wait_with_output().unwrap()
}

fn cargo(dir: &Path, path: &str, args: &[&str]) -> String {
    let mut command = Command::new(real_cargo());
    command
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_INCREMENTAL");
    let output = bounded(command);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A crate printing `one`, built once, then changed to print `two` with a source file time
/// before the build's. Returns what the rebuilt binary prints, with `prune` run in between.
fn rebuilt(prune: Option<&str>, path: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"prunecheck\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let main = dir.path().join("src/main.rs");
    std::fs::write(&main, "fn main() { println!(\"one\"); }\n").unwrap();
    cargo(dir.path(), path, &["build", "--offline", "--quiet"]);
    let binary = dir.path().join("target/debug/prunecheck");
    assert_eq!(
        String::from_utf8_lossy(&Command::new(&binary).output().unwrap().stdout),
        "one\n"
    );

    if let Some(script) = prune {
        let mut command = Command::new("bash");
        command
            .args(["-eo", "pipefail", "-c", script])
            .current_dir(dir.path())
            .env("PATH", path)
            // As in `cargo` above: the prune reads the target there (`scripts/on-dev` sets one).
            .env_remove("CARGO_TARGET_DIR");
        let output = bounded(command);
        assert!(
            output.status.success(),
            "the prune never fails the job: {output:?}"
        );
    }
    std::fs::write(&main, "fn main() { println!(\"two\"); }\n").unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(946_684_800);
    std::fs::File::options()
        .write(true)
        .open(&main)
        .unwrap()
        .set_modified(old)
        .unwrap();
    cargo(dir.path(), path, &["build", "--offline", "--quiet"]);
    String::from_utf8_lossy(&Command::new(&binary).output().unwrap().stdout).into_owned()
}

#[test]
fn a_workspace_crate_changed_after_a_restore_is_built_from_its_new_source() {
    let path = std::env::var("PATH").unwrap();
    // The control: without the prune, cargo takes the old build for the older source.
    assert_eq!(
        rebuilt(None, &path),
        "one\n",
        "the test must show a stale build"
    );
    let script = prune_script();
    assert_eq!(rebuilt(Some(&script), &path), "two\n");
}

/// The real cargo, by its absolute path: `CARGO` when the test runner sets it (`cargo nextest`
/// does, `cargo-nextest` run directly doesn't), else the first `cargo` on `PATH`. The shim must
/// never run `cargo` by name: with the shim first on `PATH`, it would run itself forever.
fn real_cargo() -> std::path::PathBuf {
    if let Some(cargo) = std::env::var_os("CARGO") {
        return cargo.into();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("cargo"))
        .find(|candidate| candidate.is_file())
        .expect("a cargo on PATH")
}

#[test]
fn before_cargo_1_93_each_workspace_member_is_cleaned() {
    // A `cargo` that refuses `clean --workspace`, as Cargo before 1.93 does.
    let shim = tempfile::tempdir().unwrap();
    let real = real_cargo();
    let cargo = shim.path().join("cargo");
    std::fs::write(
        &cargo,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do [ \"$arg\" = --workspace ] && [ \"$1\" = clean ] && exit 1; done\nexec '{}' \"$@\"\n",
            real.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&cargo).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&cargo, permissions).unwrap();
    let path = format!(
        "{}:{}",
        shim.path().display(),
        std::env::var("PATH").unwrap()
    );
    assert_eq!(rebuilt(Some(&prune_script()), &path), "two\n");
}
