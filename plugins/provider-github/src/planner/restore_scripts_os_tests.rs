//! The unpack on a GitHub-hosted Windows runner (Git Bash, the entry three folders above the
//! workspace, paths through `cygpath -u`) and on macOS (GNU tar as `gtar`), with stand-ins for
//! the tools a Linux host lacks.
use super::*;
use cigen::planning::restored::Unpacker;

/// A directory of executable stand-ins, put before the host's `PATH`.
fn tools(scratch: &Scratch, tools: &[(&str, &str)]) -> String {
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, text) in tools {
        let path = bin.join(name);
        std::fs::write(&path, text).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
    }
    format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

/// Git Bash's `cygpath -u`, for paths that are already POSIX ones.
const CYGPATH: &str = "#!/bin/sh\n[ \"$1\" = -u ] && shift\nprintf '%s\\n' \"$1\"\n";

/// A Windows runner's workspace, three folders under the `D` drive, as `D:\a\<repo>\<repo>`.
const WORKSPACE: &str = "D/a/repo/repo";

fn unpack_on(
    scratch: &Scratch,
    unpacker: Unpacker,
    path: &str,
    skipped: bool,
    restored: &str,
) -> Output {
    std::fs::create_dir_all(scratch.path(WORKSPACE)).unwrap();
    let workspace = scratch.path(WORKSPACE);
    scratch.bash(
        super::super::unpack_on(unpacker),
        &[
            ("PATH", path),
            ("GITHUB_WORKSPACE", workspace.to_str().unwrap()),
            ("CIGEN_JOB", "test"),
            ("CIGEN_PRODUCER", "build"),
            ("CIGEN_OUTPUTS", "public\n"),
            ("CIGEN_SKIPPED", if skipped { "true" } else { "" }),
            ("CIGEN_HASH", "h1"),
            ("CIGEN_KEY", "cigen/1/0/build/h1/1-1"),
            ("CIGEN_RESTORED", restored),
        ],
    )
}

/// On Windows the restored entry is read three folders above the workspace, where a hosted
/// Linux producer's `~/.cache` lands, and the run artifact from `$RUNNER_TEMP`, both through
/// `cygpath -u`.
#[test]
fn windows_reads_the_entry_where_it_lands_and_the_artifact_from_the_runners_temp() {
    let key = "cigen/1/0/build/h1/1-1";
    for (skipped, tar) in [
        (true, "D/.cache/cigen/outputs/build.tar"),
        (false, "temp/cigen-outputs/build.tar"),
    ] {
        let scratch = Scratch::new();
        let path = tools(&scratch, &[("cygpath", CYGPATH)]);
        old_tar(&scratch, tar);
        let output = unpack_on(&scratch, Unpacker::Windows, &path, skipped, key);
        assert!(output.status.success(), "{tar}: {output:?}");
        assert_eq!(scratch.read("public/app.js"), "app\n");
    }
}

/// A producer that isn't on a GitHub-hosted Linux runner saves its tar elsewhere in the entry,
/// so on Windows it lands in another folder (here, the home where Linux would read it): the job
/// fails with "its cache entry is gone" and its cause, never a silent rebuild.
#[test]
fn windows_fails_closed_when_the_entry_lands_elsewhere() {
    let scratch = Scratch::new();
    let path = tools(&scratch, &[("cygpath", CYGPATH)]);
    old_tar(&scratch, "home/.cache/cigen/outputs/build.tar");
    let output = unpack_on(
        &scratch,
        Unpacker::Windows,
        &path,
        true,
        "cigen/1/0/build/h1/1-1",
    );
    assert!(!output.status.success(), "{output:?}");
    says(
        &output,
        "but its cache entry (cigen/1/0/build/h1/1-1) is gone",
    );
    says(
        &output,
        "A Windows or macOS job finds the entry only when build runs on a GitHub-hosted Linux runner",
    );
    assert!(!scratch.repo().join("public/app.js").exists());
}

/// On macOS, too, an entry from a producer off a GitHub-hosted Linux runner lands outside the home,
/// and the job fails closed. cigen plans such a producer to run when it can tell; this is the
/// backstop for a runner it can't.
#[test]
fn macos_fails_closed_when_the_entry_lands_elsewhere() {
    let scratch = Scratch::new();
    let gnu = format!("#!/bin/sh\nexec {} \"$@\"\n", which("tar").display());
    let path = tools(&scratch, &[("gtar", &gnu)]);
    old_tar(&scratch, "home/elsewhere/.cache/cigen/outputs/build.tar");
    let output = unpack_on(
        &scratch,
        Unpacker::MacOs,
        &path,
        true,
        "cigen/1/0/build/h1/1-1",
    );
    assert!(!output.status.success(), "{output:?}");
    says(
        &output,
        "but its cache entry (cigen/1/0/build/h1/1-1) is gone",
    );
    says(
        &output,
        "A Windows or macOS job finds the entry only when build runs on a GitHub-hosted Linux runner",
    );
}

/// On macOS the unpack runs `gtar`: the image's `tar` is bsdtar, without `--skip-old-files`.
#[test]
fn macos_unpacks_with_gtar() {
    let bsdtar = "#!/bin/sh\necho 'tar: Option --skip-old-files is not supported' >&2\nexit 1\n";
    let gnu = format!("#!/bin/sh\nexec {} \"$@\"\n", which("tar").display());
    let scratch = Scratch::new();
    let path = tools(&scratch, &[("tar", bsdtar), ("gtar", &gnu)]);
    old_tar(&scratch, "home/.cache/cigen/outputs/build.tar");
    let key = "cigen/1/0/build/h1/1-1";
    let output = unpack_on(&scratch, Unpacker::MacOs, &path, true, key);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(scratch.read("public/app.js"), "app\n");

    // Linux's unpack, with the same tools, would run bsdtar and fail.
    let scratch = Scratch::new();
    let path = tools(&scratch, &[("tar", bsdtar), ("gtar", &gnu)]);
    old_tar(&scratch, "home/.cache/cigen/outputs/build.tar");
    let output = unpack_on(&scratch, Unpacker::Linux, &path, true, key);
    assert!(!output.status.success(), "{output:?}");
}

/// The host's command `name`, by `PATH`.
fn which(name: &str) -> PathBuf {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("no {name} on PATH"))
}
