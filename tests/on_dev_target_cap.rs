//! `scripts/on-dev` deletes a copy's `target/` before a run when it holds more than
//! `CIGEN_ON_DEV_TARGET_MB`, since cargo never deletes a build it no longer uses. Runs against
//! `local` with a temporary HOME, and fakes of `fleetlayer` (runs the command under the kind
//! asked for), `systemd-run` (runs the command without a scope), `protoc` and `rsync` (copies
//! nothing: the run is `true`, and CI's image has no rsync).
#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const FLEETLAYER: &str = r#"#!/bin/sh
[ "$1 $2" = "lease run" ] || exit 0
export FLEETLAYER_LEASE_KIND=$3
while [ "$1" != -- ]; do shift; done
shift
exec "$@"
"#;

const SYSTEMD_RUN: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case $1 in
    -p) shift 2 ;;
    -*) shift ;;
    *) break ;;
  esac
done
exec "$@"
"#;

fn fake(dir: &Path, name: &str, script: &str) {
    let path = dir.join(name);
    cigen_mockci::write_executable(&path, script).unwrap();
}

/// Runs `scripts/on-dev true` from a fresh checkout whose copy's `target/` holds `kb` KB, with
/// the cap at `cap_mb`, and says whether the file in `target/` is still there.
fn run(kb: usize, cap_mb: &str) -> (bool, Output) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    fake(&bin, "fleetlayer", FLEETLAYER);
    fake(&bin, "systemd-run", SYSTEMD_RUN);
    fake(&bin, "protoc", "#!/bin/sh\n");
    fake(&bin, "rsync", "#!/bin/sh\n");
    let (home, checkout) = (dir.path().join("home"), dir.path().join("checkout"));
    fs::create_dir_all(&checkout).unwrap();
    let mut init = Command::new("git");
    init.args(["init", "-q"]).current_dir(&checkout);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            init.env_remove(name);
        }
    }
    assert!(init.status().unwrap().success());
    // As in the repository, where a real rsync would otherwise delete target/ itself.
    fs::write(checkout.join(".gitignore"), "/target\n").unwrap();
    let copy = home.join(".cache/cigen-on-dev/checkouts");
    let hostname = Command::new("sh")
        .args(["-c", "hostname -s 2> /dev/null || hostname"])
        .output()
        .unwrap();
    let machine = String::from_utf8(hostname.stdout).unwrap();
    let built = copy
        .join(format!("{}-checkout", machine.trim()))
        .join("target/debug/test-binary");
    fs::create_dir_all(built.parent().unwrap()).unwrap();
    // On ZFS, `du` counts what's on disk: bytes that compress (one byte repeated) take next to
    // nothing, and a file's blocks count only once its transaction group commits, which a
    // file's own fsync doesn't do and `sync` does. Without both the copy looks under the cap.
    let mut state: u32 = 0x9E37_79B9;
    let bytes: Vec<u8> = (0..kb * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    fs::write(&built, bytes).unwrap();
    assert!(Command::new("sync").status().unwrap().success());
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
    let mut command = Command::new("sh");
    command.env_clear();
    if let Some(tmp) = std::env::var_os("TMPDIR") {
        command.env("TMPDIR", tmp);
    }
    let output = command
        .arg(script)
        .arg("true")
        .current_dir(&checkout)
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
        )
        .env("HOME", &home)
        .env("CIGEN_DEV_HOST", "local local-kind")
        .env("CIGEN_ON_DEV_TARGET_MB", cap_mb)
        .output()
        .unwrap();
    (built.exists(), output)
}

#[test]
fn a_target_over_the_cap_is_deleted_before_the_run() {
    let (kept, output) = run(3 * 1024, "2");
    assert!(output.status.success(), "{output:?}");
    assert!(!kept, "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("is over 2 MB"), "{stderr}");
}

#[test]
fn a_target_under_the_cap_stays_warm() {
    let (kept, output) = run(1024, "2");
    assert!(output.status.success(), "{output:?}");
    assert!(kept, "{output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("is over"),
        "{output:?}"
    );
}

#[test]
fn a_cap_that_isnt_a_number_is_refused() {
    let (kept, output) = run(1, "20G");
    assert!(!output.status.success());
    assert!(kept);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("whole number of MB"), "{stderr}");
}
