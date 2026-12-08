//! Tests for the `sed` reader.

use super::{Inline, read};

fn sed(command: &str) -> Inline {
    let words: Vec<&str> = command.split(' ').collect();
    read(&words)
}

#[test]
fn a_filter_script_is_read() {
    for script in [
        "s/a/b/g file",
        "-n s/^v//p",
        "-E s|a(.*)|\\1|",
        "-e 1d -e $d",
        "/^#/d",
        "-n 2,5p",
        "-n /start/,/end/p",
        "s/[[:space:]]*$//",
        "-n /x/{p;q}",
        "y/abc/xyz/",
        "\\%a%d",
        "1!d",
        "",
    ] {
        assert_eq!(sed(script), Inline::Filter, "{script}");
    }
    assert_eq!(sed("-i s/a/b/ file"), Inline::Writes);
    // GNU reads `-ie` as `-i` with the backup suffix `e`.
    assert_eq!(sed("-ie s/a/b/ file"), Inline::Writes);
    assert_eq!(sed("-Ei.bak s/a/b/ file"), Inline::Writes);
}

#[test]
fn what_runs_or_writes_a_file_is_refused() {
    for script in [
        "s/a/b/e",
        "s/a/b/w out",
        "-n w out",
        "1e date",
        "r other",
        "R other",
        "W out",
        "-f script.sed",
        "--file=script.sed",
        "1!G;h;$!d",
        "s/[/]/x/e",
        "s/[[:alpha:]/]/x/w out",
        "s/[\\]/x/e",
        "s/a/b/;e date",
        "{p",
        "}",
        "a text",
        "--follow-symlinks s/a/b/",
    ] {
        assert_eq!(sed(script), Inline::Runs, "{script}");
    }
    assert_eq!(read(&[]), Inline::Runs);
    assert_eq!(read(&["-n"]), Inline::Runs);
}
