//! #616: a step that writes content cigen can't see outside the project (`echo "$X" >>
//! /etc/hosts`), or build output or a download to a path built from a value (`go build -o
//! "$OUT/x"`, `curl -o "$X"`), may leave something different on each run with the same hash, so
//! the job always runs. Literal content, and output to a literal place, still leave it skipping.

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture};

/// `generate`'s reason the job can't skip with `command` as its one step, after a script run.
fn reason(command: &str) -> Option<String> {
    let steps = block_step(&format!("sh tools/check.sh\n{command}"));
    always_runs_warning(&fixture("", "", &steps))
}

#[test]
fn unseen_content_written_outside_the_project_always_runs() {
    for write in [
        "echo \"$X\" >> /etc/hosts",
        "echo \"$ip storage.local\" | sudo tee -a /etc/hosts",
        "printf '%s\\n' \"$HOST\" > /etc/hostname",
        "echo \"$(hostname -I) db\" | tee /etc/hosts",
        "echo `date` >> /etc/motd",
        "cat \"$F\" >> /etc/hosts",
        "echo 127.0.0.1 \"$NAME\" | sudo tee --append /etc/hosts > /dev/null",
        "getent hosts db >> /etc/hosts",
        "curl -s https://example.com/hosts >> /etc/hosts",
    ] {
        assert!(reason(write).is_some(), "{write} left the job skipping");
    }
}

#[test]
fn build_output_to_a_path_from_a_value_always_runs() {
    for build in [
        "go build -o \"$OUT/x\" ./cmd",
        "go build -o $OUT ./cmd",
        "cargo build --target-dir \"$X\"",
        "cargo build --target-dir=$X",
        "go build -o \"$(mktemp -d)/x\" ./cmd",
        "go build -o \"$RUNNER_TEMP/$X\" ./cmd",
        "cargo build --target-dir=\"$RUNNER_TEMP/$X\"",
        "go test -o \"$OUT\" ./...",
        "curl -fsSL https://example.com/x -o \"$X\"",
        "curl -fsSL https://example.com/x --output \"$X\"",
        "curl -fsSL https://example.com/x -o\"$X\"",
        "curl -fsSL https://example.com/x --output=\"$X\"",
        "curl -fsSL https://example.com/x -o \"$HOME/work/x\"",
        "curl -fsSL https://example.com/x -o \"$HOME/$X\"",
    ] {
        assert!(reason(build).is_some(), "{build} left the job skipping");
    }
}

#[test]
fn literal_content_and_places_still_skip() {
    for write in [
        "echo '127.0.0.1 db' >> /etc/hosts",
        "echo 127.0.0.1 db | sudo tee -a /etc/hosts",
        "echo \"127.0.0.1 db\" | sudo tee -a /etc/hosts > /dev/null",
        "go build -o /tmp/bin/x ./cmd",
        "cargo build --target-dir /tmp/target",
        "echo \"$X\" > /tmp/out.log",
        "echo \"$X\" > build/out.log",
        "echo \"$X\" >> \"$GITHUB_STEP_SUMMARY\"",
        "go build -o \"$RUNNER_TEMP/x\" ./cmd",
        "cargo build --target-dir \"$RUNNER_TEMP/target\"",
        "curl -fsSL https://example.com/x -o \"$RUNNER_TEMP/x\"",
        "curl -fsSL https://example.com/x -o \"$HOME/test.log\"",
        "curl -fsSL -H \"Authorization: Bearer $TOKEN\" https://example.com/x -o x",
        "cargo build --target \"$TARGET\"",
        "go test -run \"$PATTERN\" ./...",
    ] {
        assert_eq!(reason(write), None, "{write}");
    }
}
