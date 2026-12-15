//! A temporary machine for the `scripts/on-dev` tests, run against `local` with a temporary HOME,
//! and fakes of `fleetlayer` (runs the command under the kind asked for), `systemd-run` (runs the
//! command without a scope), `protoc` and `rsync` (copies nothing, and CI's image has no rsync).
// Each test binary uses part of it.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// With `FLEETLAYER_LOG` set, each lease's grant and release go in that file as lines.
const FLEETLAYER: &str = r#"#!/bin/sh
[ "$1 $2" = "lease run" ] || exit 0
export FLEETLAYER_LEASE_KIND=$3
while [ "$1" != -- ]; do shift; done
shift
[ -n "${FLEETLAYER_LOG:-}" ] || exec "$@"
echo "granted $$" >> "$FLEETLAYER_LOG"
status=0
"$@" || status=$?
echo "released $$" >> "$FLEETLAYER_LOG"
exit "$status"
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
pub struct Machine {
    dir: tempfile::TempDir,
    pub name: String,
}

impl Machine {
    pub fn new() -> Self {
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
    pub fn checkout(&self, name: &str) -> PathBuf {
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

    /// The machine's HOME.
    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    pub fn cache(&self) -> PathBuf {
        self.dir.path().join("home/.cache/cigen-on-dev")
    }

    /// The `local` box's copy of the checkout `name`.
    pub fn copy(&self, name: &str) -> PathBuf {
        (self.cache().join("checkouts")).join(format!("{}-{name}", self.name))
    }

    /// `scripts/on-dev sh -c <command>` from `checkout`, with `env` set.
    pub fn command(&self, checkout: &Path, command: &str, env: &[(&str, &str)]) -> Command {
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
        run
    }

    /// Runs `scripts/on-dev sh -c <command>` from `checkout`, with `env` set.
    pub fn run(&self, checkout: &Path, command: &str, env: &[(&str, &str)]) -> Output {
        self.command(checkout, command, env).output().unwrap()
    }

    /// The fakes' folder, put first on PATH.
    pub fn bin(&self) -> PathBuf {
        self.dir.path().join("bin")
    }
}

/// `kb` KB that don't compress. On ZFS, `du` counts what's on disk: bytes that compress (one byte
/// repeated) take next to nothing, and a file's blocks count only once its transaction group
/// commits, which a file's own fsync doesn't do and `sync` does.
pub fn incompressible(path: &Path, kb: usize) {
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
