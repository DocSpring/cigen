//! The pack, clear and unpack scripts run in bash in a scratch repository: which files the tar
//! holds, and every way a dependent could get the wrong files, failing closed instead.
use manifest::{MANIFEST, members, seal};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    /// A repository whose commit tracks `public/robots.txt`.
    fn new() -> Self {
        let scratch = Scratch {
            dir: tempfile::tempdir().unwrap(),
        };
        for dir in ["repo/public", "home", "temp"] {
            std::fs::create_dir_all(scratch.path(dir)).unwrap();
        }
        scratch.write("public/robots.txt", "robots v1\n");
        let git = |args: &[&str]| {
            let status = cigen::git::command(&scratch.repo())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(scratch.repo())
                .status()
                .unwrap();
            assert!(status.success(), "{args:?}");
        };
        git(&["init", "-q", "."]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "initial"]);
        scratch
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn repo(&self) -> PathBuf {
        self.path("repo")
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.repo().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.repo().join(file)).unwrap()
    }

    /// Runs `script` in the repository with only these variables, so git inside it never sees a
    /// commit hook's `GIT_DIR`.
    fn bash(&self, script: &str, env: &[(&str, &str)]) -> Output {
        Command::new("bash")
            .arg("-c")
            .arg(script)
            .current_dir(self.repo())
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", self.path("home"))
            .env("RUNNER_TEMP", self.path("temp"))
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn pack(&self, outputs: &str) -> Output {
        self.bash(
            super::pack(),
            &[("CIGEN_JOB", "build"), ("CIGEN_OUTPUTS", outputs)],
        )
    }

    fn packed(&self) -> PathBuf {
        self.path("temp/cigen-outputs/build.tar")
    }
}

fn says(output: &Output, text: &str) {
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(all.contains(text), "lacks {text:?}:\n{all}");
}

/// The tar's members but its manifest, sorted.
fn listing(tar: &Path) -> Vec<String> {
    let mut names: Vec<String> = members(tar)
        .into_iter()
        .filter(|name| name != MANIFEST)
        .collect();
    names.sort();
    names
}

#[test]
fn the_tar_holds_only_what_git_doesnt_track() {
    let scratch = Scratch::new();
    scratch.write("public/app.js", "app\n");
    let output = scratch.pack("public\n");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(listing(&scratch.packed()), ["public/app.js"]);
    assert_eq!(
        listing(&scratch.path("home/.cache/cigen/outputs/build.tar")),
        ["public/app.js"]
    );
}

#[test]
fn an_output_of_tracked_files_only_is_missing() {
    let scratch = Scratch::new();
    let output = scratch.pack("public\n");
    assert!(!output.status.success(), "{output:?}");
    says(
        &output,
        "lists public in artifacts:, but its steps made no file there that git doesn't track",
    );
    assert!(!scratch.packed().exists());
}

#[test]
fn a_symlink_inside_an_output_is_refused() {
    let scratch = Scratch::new();
    scratch.write("public/app.js", "app\n");
    std::os::unix::fs::symlink("/etc/passwd", scratch.repo().join("public/link")).unwrap();
    let output = scratch.pack("public\n");
    assert!(!output.status.success(), "{output:?}");
    says(&output, "hold a symlink (public/link)");
    assert!(!scratch.packed().exists());
}

/// A tar that fails partway (a file it can't read, one a step is still writing) fails the
/// step, so the producer never says it passed and saves nothing. A `tar` on `PATH` that fails
/// stands in for it, since root reads any file.
#[test]
fn a_tar_that_fails_fails_the_producer() {
    let scratch = Scratch::new();
    scratch.write("public/app.js", "app\n");
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tar = bin.join("tar");
    std::fs::write(
        &tar,
        "#!/bin/sh\necho 'tar: public/app.js: Cannot open' >&2\nexit 2\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tar, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = scratch.bash(
        super::pack(),
        &[
            ("CIGEN_JOB", "build"),
            ("CIGEN_OUTPUTS", "public\n"),
            ("PATH", &path),
        ],
    );
    assert!(!output.status.success(), "{output:?}");
    says(&output, "build's outputs couldn't be packed");
    assert!(!scratch.packed().exists());
}

fn unpack(scratch: &Scratch, skipped: bool, restored: &str) -> Output {
    let skipped = if skipped { "true" } else { "" };
    scratch.bash(
        super::unpack(),
        &[
            ("CIGEN_JOB", "test"),
            ("CIGEN_PRODUCER", "build"),
            ("CIGEN_OUTPUTS", "public\n"),
            ("CIGEN_SKIPPED", skipped),
            ("CIGEN_HASH", "h1"),
            ("CIGEN_KEY", "cigen/1/0/build/h1/1-1"),
            ("CIGEN_RESTORED", restored),
        ],
    )
}

/// A tar built where `public/robots.txt` was v1 and `public/app.js` was built.
fn old_tar(scratch: &Scratch, at: &str) {
    let source = scratch.path("old");
    std::fs::create_dir_all(source.join("public")).unwrap();
    std::fs::write(source.join("public/robots.txt"), "robots v1\n").unwrap();
    std::fs::write(source.join("public/app.js"), "app\n").unwrap();
    let tar = scratch.path(at);
    std::fs::create_dir_all(tar.parent().unwrap()).unwrap();
    let status = Command::new("tar")
        .arg("-cf")
        .arg(&tar)
        .arg("public")
        .current_dir(&source)
        .status()
        .unwrap();
    assert!(status.success());
    seal(&tar);
}

/// The new commit's tracked file wins over the tar's copy.
#[test]
fn unpacking_never_overwrites_the_checkout() {
    let scratch = Scratch::new();
    scratch.write("public/robots.txt", "robots v2\n");
    old_tar(&scratch, "temp/cigen-outputs/build.tar");
    let output = unpack(&scratch, false, "");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(scratch.read("public/robots.txt"), "robots v2\n");
    assert_eq!(scratch.read("public/app.js"), "app\n");
}

/// A stale tar in a self-hosted runner's home, after a restore that missed (empty matched key)
/// or found another key, fails with the cause and the fix and unpacks nothing.
#[test]
fn a_missed_restore_never_unpacks_a_stale_tar() {
    for restored in ["", "cigen/1/0/build/h0/1-1"] {
        let scratch = Scratch::new();
        old_tar(&scratch, "home/.cache/cigen/outputs/build.tar");
        let output = unpack(&scratch, true, restored);
        assert!(!output.status.success(), "{restored:?}: {output:?}");
        says(&output, "its cache entry (cigen/1/0/build/h1/1-1) is gone");
        says(&output, "Re-run all jobs");
        assert!(!scratch.repo().join("public/app.js").exists());
    }
    // With the planned key restored, it unpacks.
    let scratch = Scratch::new();
    old_tar(&scratch, "home/.cache/cigen/outputs/build.tar");
    let output = unpack(&scratch, true, "cigen/1/0/build/h1/1-1");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn the_clear_step_deletes_both_copies() {
    let scratch = Scratch::new();
    old_tar(&scratch, "home/.cache/cigen/outputs/build.tar");
    old_tar(&scratch, "temp/cigen-outputs/build.tar");
    let output = scratch.bash(super::clear(), &[("CIGEN_PRODUCER", "build")]);
    assert!(output.status.success(), "{output:?}");
    assert!(!scratch.path("home/.cache/cigen/outputs/build.tar").exists());
    assert!(!scratch.path("temp/cigen-outputs/build.tar").exists());
}

/// An output the tar has no file under, even with its directories, fails before unpacking.
#[test]
fn a_tar_without_an_output_fails() {
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.path("old/dist/sub")).unwrap();
    old_tar(&scratch, "temp/cigen-outputs/build.tar");
    // Rebuilt with `dist` and sealed again, as a pack of both would be.
    let status = Command::new("tar")
        .arg("-cf")
        .arg(scratch.path("temp/cigen-outputs/build.tar"))
        .arg("public")
        .arg("dist")
        .current_dir(scratch.path("old"))
        .status()
        .unwrap();
    assert!(status.success());
    seal(&scratch.path("temp/cigen-outputs/build.tar"));
    assert!(
        listing(&scratch.path("temp/cigen-outputs/build.tar")).contains(&"dist/sub/".to_string())
    );
    let output = scratch.bash(
        super::unpack(),
        &[
            ("CIGEN_JOB", "test"),
            ("CIGEN_PRODUCER", "build"),
            ("CIGEN_OUTPUTS", "public\ndist\n"),
            ("CIGEN_SKIPPED", ""),
            ("CIGEN_HASH", "h1"),
            ("CIGEN_KEY", ""),
            ("CIGEN_RESTORED", ""),
        ],
    );
    assert!(!output.status.success(), "{output:?}");
    says(&output, "has no dist");
    says(
        &output,
        "a re-run of failed jobs later than that needs Re-run all jobs",
    );
    assert!(!scratch.repo().join("public/app.js").exists());
}

#[path = "restore_scripts_workspace_tests.rs"]
mod workspace;

#[path = "restore_scripts_manifest_tests.rs"]
mod manifest;

#[path = "restore_scripts_os_tests.rs"]
mod os;
