//! `scripts/on-dev fetch` copies paths back from the box's copy to the same place in the
//! checkout. A folder named with a trailing slash (`schemas/`) once came back as its contents at
//! the checkout's root (`v1/`, `vendor/`), because rsync reads a trailing slash as "the folder's
//! contents". It runs against `local` with a temporary HOME, whose copy the test writes itself,
//! and a fake `rsync` on PATH that copies as rsync does (a trailing slash on the source means the
//! folder's contents): CI's runner image has no rsync.
#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::process::Command;

/// `command` with none of the caller's environment but `PATH` and `TMPDIR`, as in
/// `tests/on_dev_kinds.rs`.
fn isolated(command: &mut Command) -> &mut Command {
    command.env_clear();
    for name in ["PATH", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

/// A fake `rsync` in `bin`: copies its next-to-last argument into its last as rsync would, and
/// records each source it's given in `bin/sources`.
fn fake_rsync(bin: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(bin).unwrap();
    let script = bin.join("rsync");
    fs::write(
        &script,
        r#"#!/bin/sh
for last; do :; done
src=
for arg; do [ "$arg" = "$last" ] || src=$arg; done
printf '%s\n' "$src" >> "$(dirname "$0")/sources"
mkdir -p "$last"
case $src in
  */) cp -R "$src." "$last" ;;
  *) cp -R "$src" "$last" ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

fn run(dir: &Path, program: &str, args: &[&str], home: &Path) -> std::process::Output {
    let bin = home.join("bin");
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    isolated(&mut Command::new(program))
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        .env("HOME", home)
        .env("CIGEN_DEV_HOST", "local local-kind")
        .output()
        .unwrap()
}

#[test]
fn a_folder_with_a_trailing_slash_comes_back_where_it_was() {
    let base = tempfile::tempdir().unwrap();
    let home = base.path().join("home");
    let checkout = base.path().join("proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&checkout).unwrap();
    fake_rsync(&home.join("bin"));
    assert!(
        run(&checkout, "git", &["init", "-q"], &home)
            .status
            .success()
    );
    let machine = String::from_utf8(
        run(
            &checkout,
            "sh",
            &["-c", "hostname -s 2> /dev/null || hostname"],
            &home,
        )
        .stdout,
    )
    .unwrap();
    let copy = home
        .join(".cache/cigen-on-dev/checkouts")
        .join(format!("{}-proj", machine.trim()));
    fs::create_dir_all(copy.join("schemas/v1")).unwrap();
    fs::write(copy.join("schemas/v1/a.json"), "{}\n").unwrap();
    fs::create_dir_all(copy.join("docs")).unwrap();
    fs::write(copy.join("docs/b.md"), "b\n").unwrap();

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
    let output = run(
        &checkout,
        "sh",
        &[script.to_str().unwrap(), "fetch", "schemas/", "docs//"],
        &home,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(checkout.join("schemas/v1/a.json").is_file());
    assert!(checkout.join("docs/b.md").is_file());
    assert!(
        !checkout.join("v1").exists(),
        "the folder's contents came back at the root"
    );
    assert!(!checkout.join("b.md").exists());
    let sources = fs::read_to_string(home.join("bin/sources")).unwrap();
    assert!(
        sources.lines().all(|source| !source.ends_with('/')),
        "{sources}"
    );

    let output = run(
        &checkout,
        "sh",
        &[script.to_str().unwrap(), "fetch", "/"],
        &home,
    );
    assert!(!output.status.success(), "{output:?}");
}
