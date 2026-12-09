//! Round 3 of #556's review: every file is read every way (UTF-8 or Latin-1, and UTF-16 of each
//! byte order at each alignment when it holds a NUL), so a NUL in a script, ASCII after a
//! UTF-16-looking start and UTF-16 text beyond ASCII without a byte order mark all have their
//! names followed. A script the step runs from another directory finds its task runner's files
//! and relative names there.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";
const PS1_WRITES: &str = "Add-Content $env:GITHUB_PATH \"bin\"\n";
const MAKE_WRITES: &str = "s:\n\techo x >> $$GITHUB_PATH\n";

/// Whether the job with `steps` (run lines, then `make`; a line may carry its own keys) and
/// `files` (path, bytes) hashes differently twice on one commit: it always runs.
fn always_runs(steps: &[&str], files: &[(&str, Vec<u8>)]) -> bool {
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
    for (path, bytes) in files {
        repo.write(path, "");
        std::fs::write(repo.path().join(path), bytes).unwrap();
    }
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    hash() != hash()
}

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

/// `sh tools/x.sh`, which runs `tools/a.sh` (`a`), with `tools/b.sh` (`b`) and `extra`.
fn nested(a: Vec<u8>, b: &str, extra: &[(&str, Vec<u8>)]) -> bool {
    let mut files = vec![
        ("tools/x.sh", b"sh tools/a.sh\n".to_vec()),
        ("tools/a.sh", a),
        ("tools/b.sh", b.as_bytes().to_vec()),
    ];
    files.extend(extra.iter().cloned());
    always_runs(&["sh tools/x.sh"], &files)
}

#[test]
fn a_script_with_a_nul_has_its_names_followed() {
    let payload: Vec<u8> = (0..=255u8).cycle().take(1024).collect();
    for (what, a) in [
        (
            "a NUL in a comment",
            b"sh tools/b.sh\n# \x00 note\n".to_vec(),
        ),
        ("a NUL on the line", b"sh tools/b.sh # \x00\n".to_vec()),
        (
            "a self-extracting script",
            [
                b"#!/bin/sh\nsh tools/b.sh\nexit 0\n__ARCHIVE__\n".as_slice(),
                &payload,
            ]
            .concat(),
        ),
        (
            "perl's __DATA__",
            b"system('sh tools/b.sh');\n__DATA__\n\x00\x01\x02".to_vec(),
        ),
        (
            "the call after a NUL past 8000 bytes",
            [[b'#'; 8100].as_slice(), b"\n\x00\nsh tools/b.sh\n"].concat(),
        ),
    ] {
        assert!(nested(a.clone(), WRITES, &[]), "{what}: skips");
        assert!(
            !nested(a, "echo hi\n", &[]),
            "{what}: always runs without the write"
        );
    }
}

#[test]
fn ascii_after_a_utf16_looking_start_is_read() {
    let start = utf16(&"A".repeat(4100), false);
    let writes = [start.as_slice(), b"\necho x >> \"$GITHUB_PATH\"\n"].concat();
    assert!(nested(writes, "echo hi\n", &[]), "a write: skips");
    let runs = [start.as_slice(), b"\nsh tools/b.sh\n"].concat();
    assert!(nested(runs.clone(), WRITES, &[]), "a name: skips");
    assert!(
        !nested(runs, "echo hi\n", &[]),
        "always runs without the write"
    );
}

#[test]
fn utf16_beyond_ascii_without_a_mark_is_read() {
    for big in [false, true] {
        let cjk = utf16("# \u{4e2d}\u{6587}\n& ./tools/b.ps1\n", big);
        let ps1 = |text: &str| [("tools/b.ps1", text.as_bytes().to_vec())];
        assert!(nested(cjk.clone(), "", &ps1(PS1_WRITES)), "{big}: skips");
        assert!(
            !nested(cjk, "", &ps1("echo hi\n")),
            "{big}: always runs without the write"
        );
    }
    let emoji = utf16("# \u{1f600}\nsh tools/b.sh\n", false);
    assert!(nested(emoji.clone(), WRITES, &[]), "an emoji: skips");
    assert!(
        !nested(emoji, "echo hi\n", &[]),
        "an emoji: always runs without the write"
    );
}

/// A name beyond Latin-1 (`tools/中.ps1`) reads right only in its own byte order and alignment:
/// UTF-16 big-endian text, and UTF-16 little-endian at an odd offset in a binary.
#[test]
fn a_name_beyond_latin1_is_read_in_each_order_and_alignment() {
    let name = "tools/\u{4e2d}.ps1";
    let big = utf16(&format!("& ./{name}\n"), true);
    let odd = [
        b"\x7fELF\x02".as_slice(),
        &utf16(&format!("& ./{name}\n"), false),
        b"\x00\xff",
    ]
    .concat();
    for (what, a) in [("big-endian", big), ("an odd offset", odd)] {
        let ps1 = |text: &str| [(name, text.as_bytes().to_vec())];
        assert!(nested(a.clone(), "", &ps1(PS1_WRITES)), "{what}: skips");
        assert!(
            !nested(a, "", &ps1("echo hi\n")),
            "{what}: always runs without the write"
        );
    }
}

/// A script the step runs from `sub` finds its task runner's files and relative names in `sub`.
#[test]
fn a_nested_script_reads_from_where_the_step_runs() {
    let a = |text: &str| ("tools/a.sh", text.as_bytes().to_vec());
    let file = |path: &'static str, text: &str| (path, text.as_bytes().to_vec());
    let working = "sh ../tools/a.sh\n            working-directory: sub";
    for (what, step, files) in [
        (
            "cd, then make",
            "cd sub && sh ../tools/a.sh",
            vec![a("make s\n"), file("sub/Makefile", MAKE_WRITES)],
        ),
        (
            "working-directory",
            working,
            vec![a("make s\n"), file("sub/Makefile", MAKE_WRITES)],
        ),
        (
            "npm run",
            "cd pkg && sh ../tools/a.sh",
            vec![
                a("npm run setup\n"),
                file(
                    "pkg/package.json",
                    "{\"scripts\":{\"setup\":\"echo x >> $GITHUB_PATH\"}}\n",
                ),
            ],
        ),
        (
            "./b.sh",
            "cd sub && sh ../tools/a.sh",
            vec![a("./b.sh\n"), file("sub/b.sh", WRITES)],
        ),
    ] {
        assert!(always_runs(&[step], &files), "{what}: skips");
        let quiet: Vec<_> = (files.iter())
            .map(|(path, bytes)| match *path {
                "tools/a.sh" => (*path, bytes.clone()),
                _ => (*path, b"s:\n\techo hi\n".to_vec()),
            })
            .collect();
        assert!(
            !always_runs(&[step], &quiet),
            "{what}: always runs without the write"
        );
    }
}
