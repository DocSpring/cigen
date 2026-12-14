//! `scripts/on-dev` builds into one target per worker on a box (`<root>/targets/<slot>`), which
//! each of the worker's runs gets as `CARGO_TARGET_DIR`, and deletes that target before or after a
//! run when it holds more than `CIGEN_ON_DEV_TARGET_MB`, since cargo never deletes a build it no
//! longer uses. Runs against `local` with a temporary HOME, and fakes of `fleetlayer` (runs the
//! command under the kind asked for), `systemd-run` (runs the command without a scope), `protoc`
//! and `rsync` (copies nothing, and CI's image has no rsync).
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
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

/// A temporary machine: fakes on PATH, a HOME whose cache holds the `local` box's copies and
/// targets, and checkouts made on demand.
struct Machine {
    dir: tempfile::TempDir,
    name: String,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        for (name, script) in [
            ("fleetlayer", FLEETLAYER),
            ("systemd-run", SYSTEMD_RUN),
            ("protoc", "#!/bin/sh\n"),
            ("rsync", "#!/bin/sh\n"),
        ] {
            cigen_mockci::write_executable(&bin.join(name), script).unwrap();
        }
        let hostname = Command::new("sh")
            .args(["-c", "hostname -s 2> /dev/null || hostname"])
            .output()
            .unwrap();
        let name = String::from_utf8(hostname.stdout)
            .unwrap()
            .trim()
            .to_string();
        Self { dir, name }
    }

    /// A new repository at `name`, as a checkout whose copy is `<machine>-<name>`.
    fn checkout(&self, name: &str) -> PathBuf {
        let checkout = self.dir.path().join(name);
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
        checkout
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("home/.cache/cigen-on-dev")
    }

    /// The `local` box's copy of the checkout `name`.
    fn copy(&self, name: &str) -> PathBuf {
        (self.cache().join("checkouts")).join(format!("{}-{name}", self.name))
    }

    /// Runs `scripts/on-dev sh -c <command>` from `checkout`, with `env` set.
    fn run(&self, checkout: &Path, command: &str, env: &[(&str, &str)]) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
        let mut run = Command::new("sh");
        run.env_clear();
        if let Some(tmp) = std::env::var_os("TMPDIR") {
            run.env("TMPDIR", tmp);
        }
        let path = std::env::var("PATH").unwrap();
        run.args([script.to_str().unwrap(), "sh", "-c", command])
            .current_dir(checkout)
            .env(
                "PATH",
                format!("{}:{path}", self.dir.path().join("bin").display()),
            )
            .env("HOME", self.dir.path().join("home"))
            .env("CIGEN_DEV_HOST", "local local-kind")
            .envs(env.iter().copied());
        run.output().unwrap()
    }
}

/// `kb` KB that don't compress. On ZFS, `du` counts what's on disk: bytes that compress (one byte
/// repeated) take next to nothing, and a file's blocks count only once its transaction group
/// commits, which a file's own fsync doesn't do and `sync` does.
fn incompressible(path: &Path, kb: usize) {
    let mut state: u32 = 0x9E37_79B9;
    let bytes: Vec<u8> = (0..kb * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    assert!(Command::new("sync").status().unwrap().success());
}

/// Runs `true` with the worker's target holding `kb` KB and the cap at `cap_mb`, and says whether
/// that build is still there.
fn before(kb: usize, cap_mb: &str) -> (bool, Output) {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    let built = machine.cache().join("targets/w/debug/test-binary");
    incompressible(&built, kb);
    let env = [
        ("CIGEN_ON_DEV_SLOT", "w"),
        ("CIGEN_ON_DEV_TARGET_MB", cap_mb),
    ];
    let output = machine.run(&checkout, "true", &env);
    (built.exists(), output)
}

#[test]
fn a_target_over_the_cap_is_deleted_before_the_run() {
    let (kept, output) = before(3 * 1024, "2");
    assert!(output.status.success(), "{output:?}");
    assert!(!kept, "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("over 2 MB"), "{stderr}");
    assert!(stderr.contains("before this run"), "{stderr}");
}

#[test]
fn a_target_under_the_cap_stays_warm() {
    let (kept, output) = before(1024, "2");
    assert!(output.status.success(), "{output:?}");
    assert!(kept, "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("over"), "{stderr}");
}

#[test]
fn a_cap_that_isnt_a_number_is_refused() {
    let (kept, output) = before(1, "20G");
    assert!(!output.status.success());
    assert!(kept);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("whole number of MB"), "{stderr}");
}

#[test]
fn a_run_that_fills_the_target_past_the_cap_deletes_it_after() {
    let machine = Machine::new();
    let checkout = machine.checkout("checkout");
    let env = [("CIGEN_ON_DEV_SLOT", "w"), ("CIGEN_ON_DEV_TARGET_MB", "2")];
    // The run fails: its status is still the command's after the target goes.
    let fill = "head -c 3145728 /dev/urandom > \"$CARGO_TARGET_DIR/big\" && sync && exit 3";
    let output = machine.run(&checkout, fill, &env);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(!machine.cache().join("targets/w/big").exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("after this run"), "{stderr}");
}

#[test]
fn a_workers_worktrees_share_one_target() {
    let machine = Machine::new();
    let (one, two) = (machine.checkout("one"), machine.checkout("two"));
    // A copy's own target/, from before targets were shared, goes, and so does a link from an earlier run.
    incompressible(&machine.copy("two").join("target/debug/old"), 1);
    fs::create_dir_all(machine.copy("one")).unwrap();
    std::os::unix::fs::symlink("/nowhere", machine.copy("one").join("target")).unwrap();
    let env = [("CIGEN_ON_DEV_SLOT", "Cigen Tools!")];
    let output = machine.run(&one, "touch \"$CARGO_TARGET_DIR/built\"", &env);
    assert!(output.status.success(), "{output:?}");
    let output = machine.run(&two, "test -e \"$CARGO_TARGET_DIR/built\"", &env);
    assert!(output.status.success(), "{output:?}");
    // No `target` in the copy, not even a link: cigen refuses steps that write through one.
    for copy in ["one", "two"] {
        let target = machine.copy(copy).join("target");
        assert!(fs::symlink_metadata(target).is_err(), "{copy}");
    }
    // The slot's name is slugged.
    assert!(machine.cache().join("targets/cigen-tools/built").exists());
    // Another worker builds apart.
    let output = machine.run(
        &one,
        "test ! -e \"$CARGO_TARGET_DIR/built\"",
        &[("CIGEN_ON_DEV_SLOT", "x")],
    );
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_worker_without_a_slot_or_a_tab_is_this_machine_and_the_main_checkout() {
    let machine = Machine::new();
    let checkout = machine.checkout("main-checkout");
    let output = machine.run(&checkout, "true", &[]);
    assert!(output.status.success(), "{output:?}");
    let slot = format!("{}-main-checkout", machine.name.to_lowercase());
    assert!(machine.cache().join("targets").join(slot).is_dir());
}
