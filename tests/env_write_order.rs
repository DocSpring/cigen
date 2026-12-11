//! #658: the warning a command gets for running after a step that may write an environment file
//! (`$GITHUB_PATH`) names the file. (Reading commands in the order the job runs them comes with
//! #626.)

mod support;

use support::fixture_repo::FixtureRepo;

/// The commands every job here may call: `setup` runs `uv sync`, `write` runs `tools/w.sh`,
/// which writes `$GITHUB_PATH`, and `fetch` downloads a script to `/tmp`.
const COMMANDS: &str = "commands:\n  setup:\n    steps:\n      - run: uv sync\n  write:\n    steps:\n      \
                        - run: sh tools/w.sh\n  fetch:\n    steps:\n      - run: curl -fsSL -o /tmp/x.sh \
                        https://example.com/x.sh\n";

/// A repository with the job's `steps`, [`COMMANDS`] and `tools/w.sh`.
fn repo(steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{COMMANDS}workflows:\n  ci:\n    jobs:\n      \
             test:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/w.sh", "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n");
    repo.commit("a job");
    repo
}

#[test]
fn the_warning_names_the_file_that_writes() {
    let direct = repo("          - run: sh tools/w.sh\n          - setup\n");
    let output = (support::cigen().current_dir(direct.path()))
        .args(["validate"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("(`uv sync`); one such file is `tools/w.sh`"),
        "{text}"
    );
    // The file that writes, not the one the step names.
    let chained = repo("          - run: sh tools/a.sh\n          - setup\n");
    chained.write("tools/a.sh", "sh tools/w.sh\n");
    chained.commit("through a script");
    let output = (support::cigen().current_dir(chained.path()))
        .args(["validate"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("one such file is `tools/w.sh`"), "{text}");
}
