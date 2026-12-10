//! #602, across steps: `cat ci/hosts >> /etc/hosts` writes text cigen hashes, unless an earlier
//! step rewrote `ci/hosts`, may have written into the project where cigen can't tell what (a
//! program it doesn't model, an action), or `ci/hosts` isn't a file the job's hash reads; then
//! what it leaves can differ between runs, and the job always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

/// The job never skips, whatever stops it (#602's fifth review: the shortcut said this).
const NEVER: &str = "It never skips";

/// A `run:` step, as a line of the job's `steps:`.
fn run(script: &str) -> String {
    format!("          - run: '{script}'\n")
}

/// Whether the job with `steps` (lines of its `steps:`) always runs, in a project that holds
/// `ci/hosts`, with `ignore` as its `.gitignore`: it does unless `explain` reports the job with
/// neither a hash used once nor a reason it never skips, so `!runs_with(…)` means it skips.
fn runs_with(steps: &str, ignore: &str) -> bool {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("ci/hosts", "127.0.0.1 db.local\n")
    .write(".gitignore", ignore);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let explained = String::from_utf8_lossy(&output.stdout);
    let skips =
        explained.contains("Job `test`") && !explained.contains(RUNS) && !explained.contains(NEVER);
    !skips
}

fn runs(first: &str) -> bool {
    runs_with(
        &format!("{}{}", run(first), run("cat ci/hosts >> /etc/hosts")),
        "",
    )
}

#[test]
fn project_text_an_earlier_step_rewrote_always_runs() {
    for first in [
        "curl -sSL https://example.com/h > ci/hosts",
        "curl -sSLo ci/hosts https://example.com/h",
    ] {
        assert!(runs(first), "{first}");
    }
    assert!(!runs("echo ready"));
}

#[test]
fn project_text_after_a_command_or_action_cigen_does_not_model_always_runs() {
    // #602's fourth review: each may have put the server's text in `ci/hosts`.
    for first in [
        "aws s3 sync s3://b/ ci/",
        "rclone copy r:b ci",
        "rclone copyto r:b/hosts ci/hosts",
        "gh run download -n hosts -D ci",
        "gh release download v1 -p hosts -D ci",
        "azcopy copy https://example.com/hosts ci/hosts",
        "az storage blob download -c c -n hosts -f ci/hosts",
        "oras pull example.com/hosts:1 -o ci",
        "make hosts",
    ] {
        assert!(runs(first), "{first}");
    }
    let cat = run("cat ci/hosts | sudo tee -a /etc/hosts");
    for action in [
        "          - uses: actions/download-artifact@v4\n            with:\n              path: ci\n",
        "          - uses: actions/cache@v4\n            with:\n              path: ci\n              key: hosts\n",
        "          - uses: ./.github/actions/hosts\n",
    ] {
        assert!(runs_with(&format!("{action}{cat}"), ""), "{action}");
    }
    // The project's own checkout writes what the hash reads.
    let checkout =
        "          - uses: actions/checkout@v4\n            with:\n              fetch-depth: 0\n";
    assert!(!runs_with(&format!("{checkout}{cat}"), ""));
    // Within the step too.
    assert!(runs_with(
        &run("aws s3 sync s3://b/ ci/; cat ci/hosts | sudo tee -a /etc/hosts"),
        ""
    ));
}

#[test]
fn project_text_the_hash_does_not_read_always_runs() {
    // #602's fourth review: an ignored `ci/hosts` is what an earlier step put there, if anything.
    for step in [
        "cat ci/hosts | sudo tee -a /etc/hosts",
        "cat ci/hosts >> /etc/hosts",
        "cd ci && cat hosts | sudo tee -a /etc/hosts",
    ] {
        assert!(runs_with(&run(step), "ci/hosts\n"), "{step}");
        assert!(!runs_with(&run(step), ""), "{step}");
    }
    // A file the project doesn't have at all.
    assert!(runs_with(
        &run("cat ci/missing | sudo tee -a /etc/hosts"),
        ""
    ));
    // Its standard error doesn't change what goes down the pipe.
    for step in [
        "cat ci/hosts 2>/dev/null | sudo tee -a /etc/hosts",
        "cat ci/hosts 2>&1 | sudo tee -a /etc/hosts",
    ] {
        assert!(!runs_with(&run(step), ""), "{step}");
        assert!(runs_with(&run(step), "ci/hosts\n"), "{step}");
    }
}

#[test]
fn a_download_or_copy_into_a_system_file_always_runs() {
    // #602's fifth review: each writer family, with and without `sudo`.
    for step in [
        "curl -sSLo /etc/hosts https://example.com/h",
        "sudo wget -O /etc/apt/preferences.d/pin https://example.com/p",
        "gh release download v1 -p hosts -O /etc/hosts",
        "aws s3 cp s3://b/hosts /etc/hosts",
        "scp h:/etc/hosts /etc/hosts",
        "sudo rsync -a h:/etc/hosts /etc/hosts",
        "rsync /tmp/h /etc/hosts",
        "sudo ln -sf /tmp/h /etc/hosts",
    ] {
        assert!(runs_with(&run(step), ""), "{step}");
    }
    // A copy of a file an earlier step may have filled, or one the hash doesn't read.
    let synced = format!(
        "{}{}",
        run("aws s3 sync s3://b/ ci/"),
        run("cp ci/hosts /etc/hosts")
    );
    assert!(runs_with(&synced, ""));
    assert!(runs_with(&run("cp ci/hosts /etc/hosts"), "ci/hosts\n"));
    // A copy of a committed project file skips, as `cat` of one does.
    for step in [
        "cp ci/hosts /etc/hosts",
        "install -m 644 ci/hosts /etc/hosts",
    ] {
        assert!(!runs_with(&run(step), ""), "{step}");
    }
}
