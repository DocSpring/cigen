//! The generated install and hash steps as scripts, run in bash without mockci. On Linux and
//! macOS that's the host's bash; on the `windows` CI job it's Git Bash on a real Windows runner,
//! with CRLF checkouts, `\` in `RUNNER_TEMP` and the `.exe` release, which mockci can't fake.
//! The install script is also run with a stub `uname` as Git Bash on Windows (x64 and Arm).

mod support;

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use support::fixture_repo::FixtureRepo;
use support::skip::WORKFLOW;
use tempfile::{TempDir, tempdir};

/// Git Bash on Windows, bash elsewhere, or `None` (and a note on stderr) when there's none. On
/// Windows only Git Bash will do: `bash` on PATH there can be WSL's `bash.exe` in System32.
fn bash() -> Option<Command> {
    let shell = if cfg!(windows) {
        PathBuf::from(r"C:\Program Files\Git\bin\bash.exe")
    } else {
        PathBuf::from("bash")
    };
    let found = Command::new(&shell)
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    if found {
        Some(Command::new(shell))
    } else {
        eprintln!("skipping: no bash at {}", shell.display());
        None
    }
}

/// A path as bash and curl take it: `/` separators (Git Bash reads `D:/a/x`).
fn unix(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Runs `script` as GitHub runs a `shell: bash` step, or `None` without a bash to run it in.
fn run_step(script: &str, cwd: &Path, env: &[(&str, String)]) -> Option<Output> {
    let mut command = bash()?;
    command
        .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", script])
        .current_dir(cwd);
    let keep: Vec<&str> = env.iter().map(|(name, _)| *name).collect();
    for name in support::inherited_to_drop(&keep) {
        command.env_remove(name);
    }
    for (name, value) in env {
        command.env(name, value);
    }
    Some(command.output().unwrap())
}

/// A release of stub binaries for `target`, laid out like the GitHub releases.
fn stub_release(version: &str, target: &str, exe: &str) -> TempDir {
    let staging = tempdir().unwrap();
    let names: Vec<String> = [
        "cigen",
        "cigen-provider-github",
        "cigen-provider-circleci",
        "cigen-starlark",
    ]
    .iter()
    .map(|name| format!("{name}{exe}"))
    .collect();
    for name in &names {
        fs::write(staging.path().join(name), "#!/bin/sh\necho stub\n").unwrap();
    }
    let dir = tempdir().unwrap();
    let release = dir.path().join(format!("v{version}"));
    fs::create_dir_all(&release).unwrap();
    let asset = format!("cigen-{target}.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(release.join(&asset))
        .arg("-C")
        .arg(staging.path())
        .args(&names)
        .status()
        .unwrap();
    assert!(status.success());
    let digest = hex::encode(Sha256::digest(fs::read(release.join(&asset)).unwrap()));
    fs::write(
        release.join(format!("{asset}.sha256")),
        format!("{digest}  {asset}\n"),
    )
    .unwrap();
    dir
}

/// A stub `uname` that prints `system` for `-s` and `x86_64` for `-m`, as Git Bash does on both
/// Windows machines.
fn uname(system: &str) -> (&'static str, String) {
    (
        "uname",
        format!("if [ \"$1\" = -s ]; then echo {system}; else echo x86_64; fi"),
    )
}

/// Runs the install script for `version` into `temp`, with each `(name, body)` of `stubs` first
/// on PATH as a shell script, or `None` without a bash to run it in.
fn install(release: &Path, temp: &Path, version: &str, stubs: &[(&str, String)]) -> Option<Output> {
    let script = cigen::plugin::install::release_script(
        version,
        "${RUNNER_TEMP:-/tmp}/cigen",
        r#"echo "$dir/bin" >> "$GITHUB_PATH""#,
    );
    let stub_dir = tempdir().unwrap();
    for (name, body) in stubs {
        let stub = stub_dir.path().join(name);
        cigen_mockci::write_executable(&stub, &format!("#!/bin/sh\n{body}\n")).unwrap();
    }
    let path = format!(
        "{}:{}",
        stub_dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    run_step(
        &script,
        temp,
        &[
            ("CIGEN_RELEASE_URL", format!("file://{}", unix(release))),
            ("RUNNER_TEMP", temp.display().to_string()),
            ("GITHUB_PATH", temp.join("path").display().to_string()),
            ("PATH", path),
        ],
    )
}

#[cfg(unix)]
#[test]
fn the_install_step_installs_the_windows_build_under_git_bash() {
    for (system, target) in [
        ("MINGW64_NT-10.0-26100", "x86_64-pc-windows-msvc"),
        // Git Bash runs as x64 on Arm: only `uname -s` names the machine.
        ("MINGW64_NT-10.0-26200-ARM64", "aarch64-pc-windows-msvc"),
        ("MSYS_NT-10.0-26100", "x86_64-pc-windows-msvc"),
        // MSYS2's default shell, its Clang shells and Cygwin.
        ("UCRT64_NT-10.0-26100", "x86_64-pc-windows-msvc"),
        ("CLANG64_NT-10.0-26100", "x86_64-pc-windows-msvc"),
        ("CLANGARM64_NT-10.0-26200", "aarch64-pc-windows-msvc"),
        ("CYGWIN_NT-10.0-26100", "x86_64-pc-windows-msvc"),
    ] {
        let release = stub_release("9.9.9", target, ".exe");
        let temp = tempdir().unwrap();
        let Some(output) = install(release.path(), temp.path(), "9.9.9", &[uname(system)]) else {
            return;
        };
        assert!(output.status.success(), "{system}: {output:?}");
        assert!(
            temp.path().join("cigen/bin/cigen.exe").is_file(),
            "{system}"
        );
        let path = fs::read_to_string(temp.path().join("path")).unwrap();
        assert_eq!(path.trim(), format!("{}/cigen/bin", temp.path().display()));
    }
}

#[cfg(unix)]
#[test]
fn thirty_two_bit_windows_is_refused() {
    for system in ["MINGW32_NT-10.0-26100", "CLANG32_NT-10.0-26100"] {
        let release = stub_release("9.9.9", "x86_64-pc-windows-msvc", ".exe");
        let temp = tempdir().unwrap();
        let Some(output) = install(release.path(), temp.path(), "9.9.9", &[uname(system)]) else {
            return;
        };
        assert!(!output.status.success(), "{system}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("no release for 32-bit Windows"), "{stderr}");
    }
}

/// An empty `.sha256` must not pass when the sha tool prints nothing too ("" equals "").
#[cfg(unix)]
#[test]
fn an_empty_checksum_never_matches() {
    let release = stub_release("9.9.9", &support::release::target(), "");
    let asset = format!("cigen-{}.tar.gz", support::release::target());
    fs::write(release.path().join(format!("v9.9.9/{asset}.sha256")), "").unwrap();
    // A sha256sum that reads the archive and prints nothing.
    let silent = [("sha256sum", "cat >/dev/null".to_string())];
    let temp = tempdir().unwrap();
    let Some(output) = install(release.path(), temp.path(), "9.9.9", &silent) else {
        return;
    };
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("doesn't match its checksum"), "{stderr}");
    assert!(!temp.path().join("cigen/bin/cigen").exists());
}

/// `RUNNER_TEMP` is `D:\a\_temp` on Windows. Given a path with `\` in it, `sha256sum` puts a `\`
/// before the hash, so the script must read the archive from stdin.
#[cfg(unix)]
#[test]
fn a_backslash_in_the_temp_directory_still_matches_the_checksum() {
    let release = stub_release("9.9.9", &support::release::target(), "");
    let parent = tempdir().unwrap();
    let temp = parent.path().join(r"a\_temp");
    fs::create_dir_all(&temp).unwrap();
    let Some(output) = install(release.path(), &temp, "9.9.9", &[]) else {
        return;
    };
    assert!(output.status.success(), "{output:?}");
}

/// The release of the cigen under test, installed by the generated install step, and its
/// generated hash step run twice and after an input changes.
#[test]
fn the_generated_install_and_hash_steps_run_and_agree() {
    if bash().is_none() {
        return;
    }
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "inputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo testing\n",
        )
        .write("src/input.txt", "one\n")
        .generate();
    repo.commit("initial");
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()).unwrap();
    // The steps inside cigen's skip action run with their own `env` (the job's inputs) and
    // `extra`, which comes later and wins.
    let install_step = support::skip_actions::install_step(repo.path(), &workflow, "test");
    let hash_step = support::skip_actions::hash_step(repo.path(), &workflow, "test");
    let run = |step: &serde_yaml::Value, extra: &[(&str, String)]| {
        let own = support::skip_actions::env_pairs(step);
        let mut env: Vec<(&str, String)> =
            own.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        env.extend_from_slice(extra);
        run_step(step["run"].as_str().unwrap(), repo.path(), &env).expect("bash was found above")
    };

    let temp = tempdir().unwrap();
    let release = support::release::release_dir("release", false);
    let install = run(
        &install_step,
        &[
            ("CIGEN_RELEASE_URL", format!("file://{}", unix(&release))),
            ("RUNNER_TEMP", temp.path().display().to_string()),
            (
                "GITHUB_PATH",
                temp.path().join("path").display().to_string(),
            ),
            // The step runs the shared script from the checkout.
            ("GITHUB_WORKSPACE", unix(repo.path())),
        ],
    );
    assert!(install.status.success(), "{install:?}");
    let bin = PathBuf::from(fs::read_to_string(temp.path().join("path")).unwrap().trim());

    let hash = || -> String {
        let output_file = temp.path().join("output");
        let _ = fs::remove_file(&output_file);
        let separator = if cfg!(windows) { ";" } else { ":" };
        let path = format!(
            "{}{separator}{}",
            bin.display(),
            std::env::var("PATH").unwrap()
        );
        let output = run(
            &hash_step,
            &[
                ("GITHUB_OUTPUT", output_file.display().to_string()),
                ("PATH", path),
                // The job's own `RUNNER_TEMP`, as the install step had: the hash step keeps its
                // file-hash cache there, never in a `/tmp/cigen` every test run shares.
                ("RUNNER_TEMP", temp.path().display().to_string()),
                ("GITHUB_WORKSPACE", unix(repo.path())),
            ],
        );
        assert!(output.status.success(), "{output:?}");
        let outputs = fs::read_to_string(&output_file).unwrap();
        outputs
            .lines()
            .find_map(|line| line.strip_prefix("job_hash="))
            .unwrap_or_else(|| panic!("no job_hash in {outputs}"))
            .to_string()
    };
    let first = hash();
    assert_eq!(hash(), first, "the same tree must hash the same");
    repo.write("src/input.txt", "two\n");
    assert_ne!(hash(), first, "changing an input must change the hash");
}
