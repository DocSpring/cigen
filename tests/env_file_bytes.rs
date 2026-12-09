//! #529, round 2 of #556's review: a file a step reaches that isn't UTF-8 (a Latin-1 script, a
//! UTF-16 PowerShell one, a compiled helper, a `.jar` or `.pyc`) has its bytes searched for the
//! environment files, as Latin-1 and as UTF-16, and the names it holds followed. A binary
//! that holds none (an image a script copies) leaves the job skipping.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";

/// `cigen hash --job test` with `steps` (run lines, then `make`), text `files` and byte `blobs`.
fn hash(steps: &[&str], files: &[(&str, &str)], blobs: &[(&str, Vec<u8>)]) -> String {
    let steps: String = (steps.iter().chain(["make"].iter()))
        .map(|command| format!("          - run: {command}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("bin/make", "#!/bin/sh\necho not make\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    for (path, bytes) in blobs {
        repo.write(path, "");
        std::fs::write(repo.path().join(path), bytes).unwrap();
    }
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `text` after a Latin-1 comment, so it isn't UTF-8.
fn latin1(text: &str) -> Vec<u8> {
    [b"# calf\xe9\n".as_slice(), text.as_bytes()].concat()
}

/// `text` as UTF-16, little- or big-endian.
fn utf16(text: &str, big: bool) -> Vec<u8> {
    (text.encode_utf16())
        .flat_map(|unit| {
            if big {
                unit.to_be_bytes()
            } else {
                unit.to_le_bytes()
            }
        })
        .collect()
}

/// A compiled helper's bytes holding `text`.
fn binary(text: &str) -> Vec<u8> {
    [
        b"\x7fELF\x02\x01\x01\x00\xff\xfe".as_slice(),
        text.as_bytes(),
        b"\x00\xff",
    ]
    .concat()
}

/// Whether two runs of the same commit hash differently: the job always runs.
fn always_runs(steps: &[&str], files: &[(&str, &str)], blobs: &[(&str, Vec<u8>)]) -> bool {
    hash(steps, files, blobs) != hash(steps, files, blobs)
}

#[test]
fn a_reached_file_that_isnt_utf8_is_searched() {
    let make = [("Makefile", "setup:\n\t./tools/setup-path\n")];
    let script = [("tools/a.sh", "sh tools/b.sh\n")];
    let npm = [(
        "package.json",
        "{\"scripts\":{\"setup\":\"pwsh tools/b.ps1\"}}\n",
    )];
    let ps1 = "Add-Content $env:GITHUB_PATH \"bin\"\n";
    for (what, steps, files, blob, quiet) in [
        (
            "a compiled helper make runs",
            "make setup",
            &make[..],
            ("tools/setup-path", binary("GITHUB_PATH")),
            binary("x"),
        ),
        (
            "a Latin-1 script",
            "sh tools/a.sh",
            &script[..],
            ("tools/b.sh", latin1(WRITES)),
            latin1("echo hi\n"),
        ),
        (
            "a UTF-16 script",
            "npm run setup",
            &npm[..],
            ("tools/b.ps1", utf16(ps1, false)),
            utf16("echo hi\n", false),
        ),
        (
            "a UTF-16BE script",
            "npm run setup",
            &npm[..],
            ("tools/b.ps1", utf16(ps1, true)),
            utf16("echo hi\n", true),
        ),
    ] {
        assert!(
            always_runs(&[steps], files, std::slice::from_ref(&blob)),
            "{what}: skips"
        );
        assert!(
            !always_runs(&[steps], files, &[(blob.0, quiet)]),
            "{what}: always runs without the write"
        );
    }
}

#[test]
fn a_latin1_script_s_names_are_followed() {
    let files = [("tools/a.sh", "sh tools/b.sh\n"), ("tools/c.sh", WRITES)];
    let blob = ("tools/b.sh", latin1("sh tools/c.sh\n"));
    assert!(always_runs(
        &["sh tools/a.sh"],
        &files,
        std::slice::from_ref(&blob)
    ));
    let files = [
        ("tools/a.sh", "sh tools/b.sh\n"),
        ("tools/c.sh", "echo hi\n"),
    ];
    assert!(!always_runs(&["sh tools/a.sh"], &files, &[blob]));
}

#[test]
fn an_image_a_script_copies_leaves_the_job_skipping() {
    let files = [("tools/a.sh", "cp tools/logo.png out/\n")];
    let blob = ("tools/logo.png", b"\x89PNG\r\n\x1a\n\xff\xfe\x00".to_vec());
    assert!(!always_runs(&["sh tools/a.sh"], &files, &[blob]));
}
