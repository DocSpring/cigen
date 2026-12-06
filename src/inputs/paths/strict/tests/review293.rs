//! #244's first review: writes and settings the grammar must keep reading, beside the ones it
//! now refuses.

use super::{moves, refused};

#[test]
fn common_writes_and_settings_are_read() {
    for text in [
        "echo done=1 >> $GITHUB_OUTPUT\nsh tools/check.sh",
        "echo '## done' >> $GITHUB_STEP_SUMMARY || true\nsh tools/check.sh",
        "echo x > \"$RUNNER_TEMP/x.txt\"\nsh tools/check.sh",
        "echo x > /tmp/x.txt\nsh tools/check.sh",
        "echo x > \"$HOME/out.log\"\nsh tools/check.sh",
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
        (
            "for i in 1 2; do make; printf x > Makefile; done",
            "a file a program reads unnamed",
        ),
        (
            "for i in 1 2; do sh gen.sh; printf x > gen.sh; done",
            "a file the step wrote",
        ),
        (
            "f() { sh gen.sh; }\nprintf x > gen.sh\nf",
            "a function called after a write",
        ),
        (
            "printf x > \"$GITHUB_WORKSPACE/../../.cargo/bin/rustfmt\"\ncargo fmt",
            "a file cigen can't name",
        ),
        (
            "printf x > /home/runner/.cargo/bin/rustfmt\ncargo fmt",
            "a file cigen can't name",
        ),
        (
            "printf x > ~/.gitconfig\ngit log",
            "a file cigen can't name",
        ),
        (
            "printf x >> .git/config\ngit log",
            "a file a program reads unnamed",
        ),
        (
            "printf x > .git/hooks/pre-commit\ngit status",
            "a file a program reads unnamed",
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
