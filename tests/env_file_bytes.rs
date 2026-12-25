//! #529, round 2 of #556's review: a file a step reaches that isn't UTF-8 (a Latin-1 script, a
//! UTF-16 PowerShell one, a compiled helper or a `.pyc`) is read: searched for the environment
//! files, as ASCII and as UTF-16 at any offset, and its names followed. One that holds none (an
//! image a script copies) leaves the job skipping. `env_file_views.rs` has round 3's cases.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";

/// `cigen hash --job test` with `steps` (run lines, then `make`), text `files` and byte `blobs`.
fn hash(steps: &[&str], files: &[(&str, &str)], blobs: &[(&str, Vec<u8>)]) -> String {
    hash_of(&committed(steps, files, blobs))
}

/// A committed job whose steps are `steps`, then `make`, with `files` and `blobs`.
fn committed(steps: &[&str], files: &[(&str, &str)], blobs: &[(&str, Vec<u8>)]) -> FixtureRepo {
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
    repo
}

/// `cigen hash --job test` in `repo`.
fn hash_of(repo: &FixtureRepo) -> String {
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
fn a_binary_holding_a_utf16_name_at_an_odd_offset_is_found() {
    let files = [("Makefile", "setup:\n\t./tools/setup-path\n")];
    for big in [false, true] {
        let blob = [b"\x7fELF\x02".as_slice(), &utf16(WRITES, big), b"\x00\xff"].concat();
        assert!(
            always_runs(&["make setup"], &files, &[("tools/setup-path", blob)]),
            "big: {big}"
        );
    }
    // A workflow command, in any letter case.
    let blob = [
        b"\x7fELF\x02".as_slice(),
        b"echo ::ADD-PATH::/x",
        b"\x00\xff",
    ]
    .concat();
    assert!(always_runs(
        &["make setup"],
        &files,
        &[("tools/setup-path", blob)]
    ));
}

#[test]
fn a_utf16_script_s_names_are_followed() {
    let files = [("tools/a.sh", "pwsh tools/a.ps1\n"), ("tools/b.sh", WRITES)];
    for (bom, big) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut text = utf16("& ./tools/b.sh\n", big);
        if bom {
            let mark = if big { [0xfe, 0xff] } else { [0xff, 0xfe] };
            text.splice(0..0, mark);
        }
        let blob = ("tools/a.ps1", text);
        assert!(
            always_runs(&["sh tools/a.sh"], &files, std::slice::from_ref(&blob)),
            "{bom} {big}"
        );
        let quiet = [
            ("tools/a.sh", "pwsh tools/a.ps1\n"),
            ("tools/b.sh", "echo hi\n"),
        ];
        assert!(
            !always_runs(&["sh tools/a.sh"], &quiet, &[blob]),
            "{bom} {big}: without the write"
        );
    }
}

/// A large binary's words are looked up only when one is a name in the project's paths:
/// hashing a job that copies a 4 MB random file stays fast (it took 53 s when every word was
/// followed).
#[test]
fn a_large_binary_is_searched_quickly() {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let blob: Vec<u8> = (0..4 << 20)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect();
    let files = [("tools/a.sh", "cp tools/blob.gz /tmp/x\n")];
    let repo = committed(&["sh tools/a.sh"], &files, &[("tools/blob.gz", blob)]);
    // The command first: building it starts the test's local servers.
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "test"]);
    let started = std::time::Instant::now();
    let output = command.output().unwrap();
    let took = started.elapsed();
    assert!(output.status.success(), "{output:?}");
    // A debug build: 1.5 to 3.3 s on a build box, and 10.5 to 20.9 s on CI's test shards
    // (0.13.16 to 0.13.20), whose load varies. The regression this guards took 53 s on a build
    // box, so several times that on CI. A baseline measured in the same test wouldn't help:
    // cigen's own start dominates both runs, and the two vary apart under load.
    assert!(took < std::time::Duration::from_secs(40), "took {took:?}");
}

#[test]
fn an_image_a_script_copies_leaves_the_job_skipping() {
    let files = [("tools/a.sh", "cp tools/logo.png out/\n")];
    let blob = ("tools/logo.png", b"\x89PNG\r\n\x1a\n\xff\xfe\x00".to_vec());
    assert!(!always_runs(&["sh tools/a.sh"], &files, &[blob]));
}
