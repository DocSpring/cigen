//! A brace group with no comma and no `..` (`-I{}`, `{name}`) is text bash leaves as written,
//! braces and all, found in a real project's `xargs -I{} find {} …`. A group that expands, or
//! one holding anything but plain characters, is read or refused as before.

use super::refused;

const BRACE: &str = "a brace expansion other than literal alternatives";

#[test]
fn a_group_bash_leaves_as_written_is_text() {
    for text in [
        "echo -I{}",
        "echo a{}b",
        "echo x{name}y",
        "echo {name}",
        "printf '%s\\n' x{a.b}",
    ] {
        assert_eq!(refused(text), None, "{text}");
    }
    // The shape that found it: whatever else is refused, the braces aren't.
    let xargs = "script/list | xargs -I{} find {} -type d -path '*/app/models' -maxdepth 3";
    assert!(
        !refused(xargs).unwrap_or_default().contains(BRACE),
        "{xargs}"
    );
}

#[test]
fn a_group_that_expands_or_holds_more_is_as_before() {
    assert_eq!(refused("echo {a,b}"), None);
    for text in ["echo x{1..3}", "echo x{$A}", "echo x{*}", "echo x{a"] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read"));
        assert!(why.contains("brace"), "{text}: {why}");
    }
}
