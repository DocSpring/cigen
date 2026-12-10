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
fn a_checksum_check_may_read_a_pipe() {
    reads("echo \"abc  $RUNNER_TEMP/tool.tar.gz\" | sha256sum -c");
    reads("echo \"abc  /tmp/tool.tar.gz\" | sha256sum --check --strict");
    reads("echo \"abc  /tmp/tool.tar.gz\" | shasum -a 256 -c");
    reads("printf '%s  %s\\n' abc /tmp/t | sha512sum -c -");
    refuses("echo x | sha256sum", "after a pipe");
    refuses("echo x | sha256sum | sh", "after a pipe");
    refuses("echo x | sha256sum -c | sh", "after a pipe");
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
    reads("tools/check.sh \"$HOME/out\"");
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
fn a_bind_mount_may_name_the_working_directory() {
    reads("docker run --rm -v \"$PWD/apps/mobile:/w\" img /w/core/scripts/test.sh");
    // Where `-w` puts the container in the mounted project isn't modelled: still refused.
    refuses(
        "docker run --rm -v \"$PWD/apps:/w\" -w /w/core img make",
        "directory option",
    );
    reads("docker run --rm -v \"${PWD}:/w\" img true");
    reads("docker run --rm --volume=\"$PWD/apps:/w\" img true");
    refuses(
        "docker run --rm -v \"$X/apps:/w\" img true",
        "built from a variable",
    );
    refuses(
        "docker run --rm -v \"$PWD/$X:/w\" img true",
        "built from a variable",
    );
    refuses(
        "docker run --rm img cat \"$PWD/x\"",
        "built from a variable",
    );
    refuses("cat \"$PWD/../x\"", "");
}
