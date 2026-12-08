//! #434: deleting what `find` finds (`-exec rm … {} +`, or `| xargs rm`) runs no script and
//! can't add a read, so it's read when its targets stay inside where `find` starts. Anything
//! else stays refused.

use super::{moves, refused};

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

#[test]
fn deleting_what_a_confined_find_finds_is_read() {
    for text in [
        "find examples -mindepth 1 -maxdepth 1 -type d ! -name web -exec rm -rf -- {} +",
        "find examples -mindepth 1 -maxdepth 1 -type d ! -name web -exec rm -rf -- '{}' +",
        "find examples -type d -name tmp -execdir rm -r \"{}\" ';'",
        "find . -name tmp -exec rm -f {} +",
        "find -P a/b c '(' -name x -o -iname y ')' -exec rm {} +",
        "find examples -mindepth 1 -maxdepth 1 -type d ! -name web -print0 | xargs -0 rm -rf --",
        "find examples -type f -print | xargs -r rm -f",
        "env find tools -exec rm -rf {} +",
        // `{}` is a word bash leaves as it is.
        "echo {}",
    ] {
        read(&format!("cd a; {text}"));
    }
}

#[test]
fn any_other_find_or_xargs_stays_refused() {
    for text in [
        // A program other than `rm`, or `rm` given more than the placeholder.
        "find tools -exec sh {} +",
        "find tools -exec rm -rf {} x +",
        "find tools -exec rm -rf x {} +",
        "find tools -exec rm -rf x +",
        "find tools -exec ./rm {} +",
        "find tools -exec rm {} + -exec sh {} +",
        "find tools -ok rm {} ';'",
        // Targets outside where it starts, or followed through a symlink.
        "find .. -exec rm -rf {} +",
        "find a/../.. -exec rm -rf {} +",
        "find /tmp -exec rm -rf {} +",
        "find ~/x -exec rm -rf {} +",
        "find -L tools -exec rm -rf {} +",
        "find tools -follow -exec rm -rf {} +",
        // A test that reads or writes a file, or one cigen doesn't know.
        "find tools -newer x -exec rm {} +",
        "find tools -fprint out -exec rm {} +",
        // `xargs rm` after anything but a confined `find`, or with targets of its own.
        "cat list | xargs rm -rf",
        "find .. -print0 | xargs -0 rm -rf",
        "find tools -print0 | sort -z | xargs -0 rm -rf",
        "find tools -print0 | xargs -0 rm -rf x",
        "find tools -print0 | xargs -0 -I F rm F",
        "xargs rm < list",
    ] {
        let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        assert!(
            got.contains("`find` running") || got.contains("`xargs` running"),
            "{text}: {got}"
        );
    }
    // `{}` inside a word is still a brace expansion, and PowerShell's is a script block.
    refused_because("echo a{}b", "a brace expansion");
    refused_because("echo {}x", "a brace expansion");
}
