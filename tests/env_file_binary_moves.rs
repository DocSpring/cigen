//! Round 8 of #556's review: a file is binary only when it isn't UTF-8 and holds a NUL. There a
//! computed target is dropped (more often bytes that look like one), while literal moves count.
//! A UTF-8 script with a NUL in a comment, or a Latin-1 Makefile, is read as text, every rule
//! applying. `$INIT_CWD` is where the command runs in a `package.json` script, never in a shell
//! script.

mod support;

use support::fixture_repo::FixtureRepo;

const MAKE_WRITES: &str = "s:\n\techo x >> $$GITHUB_PATH\n";
const MAKE_QUIET: &str = "s:\n\techo x\n";

/// Whether the job running `step`, then `make` (which reads its files in every directory a move
/// before it leads to), with text `files` and byte `blobs`, hashes differently on two runs of one
/// commit: it always runs.
fn always_runs(step: &str, files: &[(&str, &str)], blobs: &[(&str, Vec<u8>)]) -> bool {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: {step}\n          - run: make\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    for (path, bytes) in blobs {
        repo.write(path, "");
        std::fs::write(repo.path().join(path), bytes).unwrap();
    }
    repo.commit("a job");
    let hash = || {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    hash() != hash()
}

/// A compiled helper's bytes holding `text` between NULs, as a string sits in one: not UTF-8.
fn binary(text: &str) -> Vec<u8> {
    [
        b"\x7fELF\x02\x01\xff\xfe\x00".as_slice(),
        text.as_bytes(),
        b"\x00\xff",
    ]
    .concat()
}

#[test]
fn a_text_file_with_a_nul_or_in_latin1_is_read_as_text() {
    // A literal move, then a task runner that reads its files where the move leads.
    let nul = ("a.sh", b"# \x00\ncd sub && sh ../tools/b.sh\n".to_vec());
    assert!(always_runs(
        "sh a.sh",
        &[("tools/b.sh", "make s\n"), ("sub/Makefile", MAKE_WRITES)],
        std::slice::from_ref(&nul)
    ));
    assert!(!always_runs(
        "sh a.sh",
        &[("tools/b.sh", "make s\n"), ("sub/Makefile", MAKE_QUIET)],
        &[nul]
    ));
    // A computed option value in a UTF-8 script with a NUL refuses.
    let computed = ("a.sh", b"# \x00\nmake -C \"$D\" s\n".to_vec());
    assert!(always_runs("sh a.sh", &[], &[computed]));
    let latin1 = (
        "Makefile",
        b"# calf\xe9\nt:\n\tcd sub && sh ../tools/b.sh\n".to_vec(),
    );
    assert!(always_runs(
        "make s",
        &[("tools/b.sh", "make s\n"), ("sub/Makefile", MAKE_WRITES)],
        std::slice::from_ref(&latin1)
    ));
    assert!(!always_runs(
        "make s",
        &[("tools/b.sh", "make s\n"), ("sub/Makefile", MAKE_QUIET)],
        &[latin1]
    ));
}

#[test]
fn a_binary_drops_only_computed_option_values() {
    let writes = [
        ("a.sh", "./tools/helper\n"),
        ("tools/b.sh", "make s\n"),
        ("sub/Makefile", MAKE_WRITES),
    ];
    let quiet = [writes[0], writes[1], ("sub/Makefile", MAKE_QUIET)];
    let helper = |text: &str| ("tools/helper", binary(text));
    // A computed option value: bytes that look like one.
    assert!(!always_runs("sh a.sh", &quiet, &[helper("x -C$Q y")]));
    // A literal move counts.
    assert!(always_runs(
        "sh a.sh",
        &writes,
        &[helper("cd sub; sh ../tools/b.sh")]
    ));
    assert!(!always_runs(
        "sh a.sh",
        &quiet,
        &[helper("cd sub; sh ../tools/b.sh")]
    ));
    // A computed `cd` too: in a PNG, `cd` and a backquote between control bytes.
    assert!(!always_runs(
        "sh a.sh",
        &quiet,
        &[helper("cd \"$D\"; sh ../tools/b.sh")]
    ));
}

#[test]
fn init_cwd_is_where_an_npm_script_runs_only() {
    let npm = "{\"scripts\":{\"setup\":\"cd $INIT_CWD/sub && sh ../tools/b.sh\"}}\n";
    let files = |makefile| {
        [
            ("package.json", npm),
            ("tools/b.sh", "make s\n"),
            ("sub/Makefile", makefile),
        ]
    };
    assert!(!always_runs("npm run setup", &files(MAKE_QUIET), &[]));
    assert!(always_runs("npm run setup", &files(MAKE_WRITES), &[]));
    // In a shell script it's a variable like any other.
    let sh = [
        ("a.sh", "cd \"$INIT_CWD/sub\" && sh ../tools/b.sh\n"),
        ("tools/b.sh", "make s\n"),
        ("sub/Makefile", MAKE_QUIET),
    ];
    assert!(always_runs("sh a.sh", &sh, &[]));
}

/// Round 9: a binary file's text before its first NUL is read as text (a makeself installer's
/// shell header, a Makefile with a NUL after its recipe), and so is a Latin-1 Makefile. A
/// Makefile is a task runner's file, so its recipes count by their text alone: a write there
/// refuses, a computed `cd` doesn't (`tests/env_file_task_runner.rs`).
#[test]
fn a_binary_s_text_before_its_first_nul_is_text() {
    let installer = [
        b"#!/bin/sh\ncd \"$D\"; make s\n".as_slice(),
        b"\x00\xff\xfe payload",
    ]
    .concat();
    assert!(always_runs(
        "sh tools/install.sh",
        &[],
        &[("tools/install.sh", installer)]
    ));
    let makefile = [b"t:\n\techo X=1 >> $$GITHUB_ENV\n".as_slice(), b"\x00\xff"].concat();
    assert!(always_runs("make t", &[], &[("Makefile", makefile)]));
    let latin1 = b"# calf\xe9\nt:\n\techo X=1 >> $$GITHUB_ENV\n".to_vec();
    assert!(always_runs("make t", &[], &[("Makefile", latin1)]));
    let computed = [b"t:\n\tcd \"$D\" && make s\n".as_slice(), b"\x00\xff"].concat();
    assert!(!always_runs("make t", &[], &[("Makefile", computed)]));
}

/// Round 10: a binary file's clean lines are read as text wherever they sit (a NUL first, a NUL
/// on an earlier line), and a UTF-16LE script with a BOM is read as UTF-16.
#[test]
fn a_binary_file_s_clean_lines_are_text() {
    let first = b"\x00#!/bin/sh\ncd \"$D\" && make s\n".to_vec();
    assert!(always_runs(
        "sh tools/install.sh",
        &[],
        &[("tools/install.sh", first)]
    ));
    let colon = b"#!/bin/sh\n: \x00\ncd \"$D\" && make s\n".to_vec();
    assert!(always_runs(
        "sh tools/install.sh",
        &[],
        &[("tools/install.sh", colon)]
    ));
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend(
        "cd \"$D\" && make s\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    assert!(always_runs(
        "sh tools/install.sh",
        &[],
        &[("tools/install.sh", utf16)]
    ));
}

/// Round 11: the shape of cigen's own `scripts/tool`, a computed `tar -C` into a temporary
/// folder, leaves the job skipping; the same after a `PATH` change always runs.
#[test]
fn an_extractor_s_destination_leaves_the_job_skipping() {
    let tool = "work=$(mktemp -d)\nmkdir -p \"$work/unpacked\"\ntar -xzf \"$work/a.tar.gz\" -C \"$work/unpacked\"\n";
    assert!(!always_runs(
        "sh tools/install.sh",
        &[],
        &[("tools/install.sh", tool.as_bytes().to_vec())]
    ));
    let path = format!("PATH=\"$PWD/bin:$PATH\"\n{tool}");
    assert!(always_runs(
        "sh tools/install.sh",
        &[],
        &[("tools/install.sh", path.into_bytes())]
    ));
}
