//! #613: common steps the reader proves harmless, each beside the risky neighbour that still refuses.

use super::refused;

fn reads(step: &str) {
    assert_eq!(refused(step), None, "{step}");
}

fn refuses(step: &str, why: &str) {
    let got = refused(step);
    assert!(
        got.as_deref().is_some_and(|got| got.contains(why)),
        "{step}: {got:?}"
    );
}

#[test]
fn a_checksum_check_of_downloads_may_read_a_checklist_echo_prints() {
    reads("echo \"abc  $RUNNER_TEMP/tool.tar.gz\" | sha256sum -c");
    reads("echo \"abc  ${RUNNER_TEMP}/tool.tar.gz\" | sha256sum --check --strict");
    reads("echo \"abc  /tmp/tool.tar.gz\" | shasum -a 256 -c");
    reads("echo \"abc  /tmp/tool.tar.gz\" | sha512sum -c -");
    // A GitHub-hosted runner checks the project out under `$HOME` (#618 review).
    refuses(
        "echo \"abc  $HOME/work/r/r/vendor/tool.bin\" | sha256sum -c",
        "after a pipe",
    );
    refuses(
        "echo \"abc  ${HOME}/tool.tar.gz\" | sha256sum -c",
        "after a pipe",
    );
    // A checklist file in place of the pipe's (#620).
    refuses(
        "echo \"abc  /tmp/t\" | sha256sum -c vendor/SHA256SUMS",
        "a checksum check",
    );
    // The check reads the files its checklist names: one in the project isn't hashed.
    refuses(
        "echo \"abc  vendor/tool.bin\" | sha256sum -c",
        "after a pipe",
    );
    refuses("cat vendor/SHA256SUMS | sha256sum -c", "after a pipe");
    refuses("grep tool SHA256SUMS | sha256sum -c", "after a pipe");
    refuses("echo \"abc  $TOOL\" | sha256sum -c", "after a pipe");
    refuses(
        "echo \"abc  $RUNNER_TEMP/$X\" | sha256sum -c",
        "after a pipe",
    );
    refuses(
        "echo \"abc  $RUNNER_TEMP/*.tgz\" | sha256sum -c",
        "after a pipe",
    );
    refuses(
        "echo \"abc  $RUNNER_TEMP/../../x\" | sha256sum -c",
        "after a pipe",
    );
    refuses(
        "curl -sSL https://example.com/SUMS | sha256sum -c",
        "after a pipe",
    );
    // A digest of the pipe opens nothing (#771); a shell after it still runs what it prints.
    reads("echo x | sha256sum");
    refuses("echo x | sha256sum | sh", "after a pipe");
    refuses("echo \"abc  /tmp/t\" | sha256sum -c | sh", "after a pipe");
}

#[test]
fn command_may_look_a_program_up() {
    reads("command -v tmux || sudo apt-get install -y tmux");
    reads("command -V tmux");
    reads("if ! command -v jq >/dev/null; then echo missing; fi");
    refuses("command ls", "through `command`");
    refuses("command -p ls", "through `command`");
}

#[test]
fn a_literal_script_may_take_a_known_place() {
    reads("scripts/collect-skills \"$RUNNER_TEMP/skills\"");
    reads("./tools/check.sh \"${RUNNER_TEMP}/out\" --fast");
    // `$HOME` holds the checkout on a GitHub-hosted runner (#618 review).
    refuses("tools/check.sh \"$HOME/out\"", "");
    refuses("tools/check.sh \"$HOME/work/r/r/vendor/x\"", "");
    refuses("tools/check.sh \"$X/out\"", "built from a variable");
    refuses(
        "tools/check.sh \"$RUNNER_TEMP/$X\"",
        "built from a variable",
    );
    refuses("$D/check.sh out", "");
    refuses("sh \"$RUNNER_TEMP/x.sh\"", "built from a variable");
    refuses(
        "/opt/check.sh \"$RUNNER_TEMP/out\"",
        "built from a variable",
    );
}

#[test]
fn a_bind_mount_of_the_working_directory_still_refuses() {
    // The container runs project scripts cigen doesn't hash.
    refuses(
        "docker run --rm -v \"$PWD/apps:/w\" img /w/scripts/test.sh",
        "built from a variable",
    );
    refuses(
        "docker run --rm -v \"$X/apps:/w\" img true",
        "built from a variable",
    );
}

#[test]
fn a_known_place_holds_no_glob() {
    // A glob may match a script the step downloaded (#618 review).
    for step in [
        "tools/check.sh \"$RUNNER_TEMP\"/*.sh",
        "tools/check.sh \"$RUNNER_TEMP/x\".s?",
        "tools/check.sh \"$RUNNER_TEMP/[ab].sh\"",
        "tools/check.sh $RUNNER_TEMP/*.sh",
        "tools/check.sh \"$RUNNER_TEMP/{a,b}.sh\"",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
}

#[test]
fn a_checklist_from_a_redirect_or_after_dashes_refuses() {
    // The check would read a committed file in place of the echoed list (#618 review).
    for step in [
        "echo \"abc  /tmp/t\" | sha256sum -c - < vendor/SHA256SUMS",
        "echo \"abc  /tmp/t\" | sha256sum -c 0< vendor/SHA256SUMS",
        "echo \"abc  /tmp/t\" | sha256sum -c <vendor/SHA256SUMS",
        "echo \"abc  /tmp/t\" | sha256sum -c -- -SUMS",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
    reads("echo \"abc  /tmp/t\" | sha256sum -c -- -");
    reads("echo \"abc  /tmp/t\" | sha256sum -c 2>/dev/null");
}

#[test]
fn a_known_place_never_climbs() {
    for step in [
        "tools/check.sh \"$RUNNER_TEMP/../r/r/vendor/x\"",
        "tools/check.sh \"${RUNNER_TEMP}/a/../../x\"",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
}
