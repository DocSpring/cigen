//! #244's first review: writes and settings the grammar must keep reading, beside the ones it
//! now refuses.

use super::{moves, refused};

#[test]
fn common_writes_and_settings_are_read() {
    for text in [
        "echo done=1 >> $GITHUB_OUTPUT\nsh tools/check.sh",
        "echo '## done' >> $GITHUB_STEP_SUMMARY || true\nsh tools/check.sh",
        "echo x > \"$GITHUB_WORKSPACE/out.log\"\nsh tools/check.sh",
        "cargo test 2>&1 | tee test.log\nsh tools/check.sh",
        "echo x > /dev/null\nsh tools/check.sh",
        "BUNDLE_PATH=$PWD/vendor/bundle sh tools/check.sh",
        "TZ=Europe/London sh tools/check.sh",
        "for f in a b; do echo $f >> list.txt; done\nsh tools/check.sh",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

#[test]
fn writes_cigen_cant_follow_are_refused() {
    for (text, why) in [
        // Outside the project, a program may read the file (`$RUNNER_TEMP/x.txt` may be a
        // makefile `MAKEFILES` names).
        (
            "echo x > \"$RUNNER_TEMP/x.txt\"\nsh tools/check.sh",
            "a write to a file a program may read",
        ),
        (
            "echo x > /tmp/x.txt\nsh tools/check.sh",
            "a write to a file a program may read",
        ),
        (
            "echo x > \"$HOME/out.log\"\nsh tools/check.sh",
            "a write to a file a program may read",
        ),
        (
            "echo x > CMakeLists.txt\ncmake .",
            "a file the step wrote, run or read",
        ),
        (
            "for i in 1 2; do make; printf x > Makefile; done",
            "a file the step wrote, run or read",
        ),
        (
            // Its second time round, the loop runs the file it wrote.
            "for i in 1 2; do sh gen.sh; printf x > gen.sh; done",
            "a file the step wrote, run or read",
        ),
        (
            "f() { sh gen.sh; }\nprintf x > gen.sh\nf",
            "a write to a file a program may read",
        ),
        // A write to a log leaves later commands alone, but not a function that runs the log.
        (
            "f() { sh out.log; }\nprintf x > out.log\nf",
            "a function called after a write",
        ),
        (
            "printf x > \"$GITHUB_WORKSPACE/../../.cargo/bin/rustfmt\"\ncargo fmt",
            "a write outside the project",
        ),
        (
            "printf x > /home/runner/.cargo/bin/rustfmt\ncargo fmt",
            "a write outside the project",
        ),
        (
            "printf x > ~/.gitconfig\ngit log",
            "a write outside the project",
        ),
        (
            "printf x >> .git/config\ngit log",
            "a directory that configures a program",
        ),
        (
            "printf x > .git/hooks/pre-commit\ngit status",
            "a directory that configures a program",
        ),
        (
            "GITHUB_OUTPUT=Makefile\necho x > $GITHUB_OUTPUT\nmake",
            "a variable the runner sets",
        ),
        ("echo '::add-path::tools'", "a workflow command"),
        (
            "X=tools/x.sh\nexport X\nmake",
            "a file that may be in the checkout",
        ),
    ] {
        let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        assert!(got.contains(why), "{text}: {got}");
    }
}

/// A download to stdout or a device writes no file; one to a file is a write.
#[test]
fn a_download_writes_only_to_a_file() {
    for text in [
        "curl -fsS -o /dev/null https://example.com\nsh tools/check.sh",
        "curl -fsSo /dev/null https://example.com\nsh tools/check.sh",
        "curl --output=/dev/null https://example.com\nsh tools/check.sh",
        "curl -fsS https://example.com | jq .\nsh tools/check.sh",
        "wget -qO- https://example.com | jq .\nsh tools/check.sh",
        "wget -q -O - https://example.com | jq .\nsh tools/check.sh",
        "wget --spider https://example.com\nsh tools/check.sh",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
    for text in [
        "curl -fsS -o gen.sh https://example.com\nsh tools/check.sh",
        "curl -fsSo gen.sh https://example.com\nsh tools/check.sh",
        "curl -O https://example.com/gen.sh\nsh tools/check.sh",
        "curl -o /dev/null -o gen.sh https://example.com https://example.com\nsh tools/check.sh",
        "wget https://example.com/gen.sh\nsh tools/check.sh",
        "wget -O gen.sh https://example.com\nsh tools/check.sh",
    ] {
        assert!(
            refused(text).is_some_and(|why| why.contains("download")),
            "{text}: {:?}",
            refused(text)
        );
    }
}
