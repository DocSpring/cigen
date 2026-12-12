//! #503's review (#500): writes whose files cigen can't list from the command's words carry to
//! later steps as unnamed, so the job always runs: downloads named by their URL, clones and git
//! updates, extractions, directory copies, a writer found among another command's words, and a
//! target named by a token. A local composite action is checked against what earlier steps
//! wrote. A package tool's `install` subcommand carries nothing.

mod support;

use support::working_directory::{always_runs_warning, fixture, step};

const UNNAMED: &str = "an earlier step wrote a file cigen can't name";

/// Steps for `first` (named Fetch) and then `second` (named Run tests). A step starting with
/// `uses:` is written as it stands.
fn steps(first: &str, second: &str) -> String {
    let second = match second.strip_prefix("uses: ") {
        Some(action) => format!("          - name: Run tests\n            uses: {action}\n"),
        None => step(second),
    };
    format!("          - run:\n              name: Fetch\n              command: {first}\n{second}")
}

fn warning(first: &str, second: &str) -> Option<String> {
    let repo = fixture("", "", &steps(first, second));
    repo.write(
        ".github/actions/check/action.yml",
        "name: check\nruns:\n  using: composite\n  steps:\n    - run: sh run.sh\n      shell: bash\n",
    );
    // `npx playwright` runs the copy the project declares (#715).
    repo.write(
        "package.json",
        "{\"devDependencies\": {\"playwright\": \"^1.0.0\"}}\n",
    );
    repo.commit("an action");
    always_runs_warning(&repo)
}

fn always_runs_because(first: &str, second: &str, why: &str) {
    let said =
        warning(first, second).unwrap_or_else(|| panic!("{first} then {second}: no warning"));
    assert!(said.contains(why), "{first} then {second}: {said}");
}

#[test]
fn a_download_named_by_its_url_or_a_git_update_leaves_later_steps_unfollowed() {
    for first in [
        "wget https://example.com/out.sh",
        "curl -sSfLO https://example.com/out.sh",
        "curl -sSfL --remote-name-all https://example.com/out.sh",
        "curl -sSfLOJ https://example.com/dl",
        "aws s3 cp s3://bucket/out.sh .",
        "gsutil cp gs://bucket/out.sh .",
        "git clone https://github.com/example/tools",
        "git checkout other-branch",
        "git pull https://github.com/example/tools main",
        "tar -xzf vendor.tgz",
    ] {
        always_runs_because(first, "sh tools/check.sh", UNNAMED);
    }
}

#[test]
fn a_directory_copy_leaves_later_steps_unfollowed() {
    for first in [
        "cp -r vendor/. .",
        "rsync -a vendor/ ./",
        "cp -rT vendor dist",
        "mv vendor dist",
        // rsync copies a directory's files with -d, --dirs or a file list, and from a source
        // ending in `/` whatever its options (#503 round 2).
        "rsync -d vendor.d ./",
        "rsync --dirs vendor.d ./",
        "rsync --files-from=list.txt vendor.d .",
        "mkdir -p dist && rsync -lpt vendor/ ./",
    ] {
        always_runs_because(first, "sh tools/check.sh", UNNAMED);
    }
}

#[test]
fn a_target_named_by_a_token_leaves_later_steps_unfollowed() {
    always_runs_because(
        "curl -sSf https://example.com/x > \"out-${{ github.job }}.sh\"",
        "sh out-test.sh",
        UNNAMED,
    );
}

/// `cigen hash --job test` with `first`, then the local action, as the job's steps.
fn hash_with_action(first: &str) -> String {
    let repo = fixture("", "", &steps(first, "uses: ./.github/actions/check"));
    repo.write(
        ".github/actions/check/action.yml",
        "name: check\nruns:\n  using: composite\n  steps:\n    - run: sh run.sh\n      shell: bash\n",
    );
    repo.commit("an action");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A local action whose step runs a file an earlier step wrote leaves the job unhashable (a new
/// hash on every run, the same commit), and one that runs none of them doesn't.
#[test]
fn a_local_action_that_runs_what_an_earlier_step_wrote() {
    let first = "printf 'echo hi' > run.sh";
    assert_ne!(hash_with_action(first), hash_with_action(first));
    let first = "printf 'echo hi' > data.log";
    assert_eq!(hash_with_action(first), hash_with_action(first));
}

/// A browser download names browsers, not files; a copy of named files names them; a local
/// action after a write it doesn't name is read.
#[test]
fn named_writes_and_package_installs_still_skip() {
    for (first, second) in [
        (
            "npx playwright install --with-deps chromium firefox webkit",
            "GRID_TEST_BROWSER=firefox sh tools/check.sh",
        ),
        ("cp tools/check.sh tools/copy.sh", "sh tools/check.sh"),
        ("mv report.txt report.log", "sh tools/check.sh"),
        ("rsync -t tools/check.sh tools/copy.sh", "sh tools/check.sh"),
        (
            "curl -sSf https://example.com/x -o data.json",
            "uses: ./.github/actions/check",
        ),
    ] {
        assert_eq!(warning(first, second), None, "{first} then {second}");
    }
}
