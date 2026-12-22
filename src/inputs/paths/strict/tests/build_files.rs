//! #659: a build tool that reads a build file the step or an earlier one wrote runs a file cigen
//! never saw, as `sh gen.sh` after a write to `gen.sh` does. A build tool after any other write
//! is refused for the file a committed build file may include.

use super::{moves, refused};

const RUNS: &str = "a file the step wrote, run or read by a command that may run it";
const BUILD: &str = "a build tool after a write";

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

#[test]
fn a_build_tool_reading_a_written_build_file_runs_it() {
    for text in [
        "shuf a -o Makefile; make",
        "shuf a -o Makefile\nmake all",
        "echo all: > GNUmakefile\ngmake",
        "uniq in.txt makefile\nmake",
        "shuf a -o rules.mk\nmake",
        "echo x > CMakeLists.txt\ncmake -B build",
        "echo x > build.ninja\nninja",
        "echo x > justfile\njust test",
        "echo x > Taskfile.yml\ntask build",
        "echo x > Rakefile\nrake test",
        "echo x > Cargo.toml\ncargo build",
        "echo x > go.mod\ngo build ./...",
        // Behind a wrapper or by a path.
        "shuf a -o Makefile\nnice make",
        "shuf a -o Makefile\n/usr/bin/make",
        "shuf a -o Makefile\nflock l make all",
    ] {
        refused_because(text, RUNS);
    }
}

#[test]
fn a_build_tool_after_any_other_write_is_refused_for_what_it_may_include() {
    for text in [
        "echo x > rules.txt\nmake all",
        "echo x > rules.txt\nflock l make all",
        "echo x > out.log\nmake",
    ] {
        refused_because(text, BUILD);
    }
    // A build tool that reads no build file of that name is refused for the write.
    let got = refused("echo x > Cargo.toml\nmake").unwrap();
    assert!(!got.contains(RUNS), "{got}");
}
