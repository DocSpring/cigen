//! Round 12 of #556's review: documentation a script names (`scripts/changelog` reading
//! `CHANGELOG.md`) is searched for its code alone, so prose mentioning `$GITHUB_PATH` leaves the
//! job skipping, while a write in a fence counts; documentation a text may run (`sh README.md`,
//! `. ./notes.md`) is read whole.

mod support;

use support::fixture_repo::FixtureRepo;

/// Whether the job running `step`, then `make`, with `files`, hashes differently on two runs of
/// one commit: it always runs.
fn always_runs(step: &str, files: &[(&str, &str)]) -> bool {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: {step}\n          - run: make\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("Makefile", "s:\n\techo x\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    hash() != hash()
}

const PROSE: &str = "# Changes\n\n- A step that runs a script writing `$GITHUB_PATH` now counts.\n";
const FENCED: &str = "# Setup\n\n```sh\necho bin >> \"$GITHUB_PATH\"\n```\n";
const CHANGELOG: &str = "#!/bin/sh\n# Checks CHANGELOG.md.\nCHANGELOG=CHANGELOG.md\ngrep -q '^## Unreleased' \"$CHANGELOG\" && exit 1\nexit 0\n";

#[test]
fn documentation_a_script_reads_is_searched_for_its_code() {
    let step = "sh scripts/changelog";
    assert!(!always_runs(
        step,
        &[("scripts/changelog", CHANGELOG), ("CHANGELOG.md", PROSE)]
    ));
    assert!(always_runs(
        step,
        &[("scripts/changelog", CHANGELOG), ("CHANGELOG.md", FENCED)]
    ));
}

#[test]
fn documentation_a_text_may_run_is_read_whole() {
    let prose_write = "Run this, then echo bin >> \"$GITHUB_PATH\".\n";
    assert!(always_runs("sh README.md", &[("README.md", prose_write)]));
    let dotted = "#!/bin/sh\n. ./notes.md\n";
    assert!(always_runs(
        "sh tools/a.sh",
        &[("tools/a.sh", dotted), ("tools/notes.md", prose_write)]
    ));
}

/// Round 13: a doc mentioned anywhere but a comment, a read-only program's argument or a variable
/// that reaches only those is read whole: copied or linked and run, run as a program, awk's
/// program file, a Makefile's `include`, `MAKEFILES` and a justfile's `import`.
#[test]
fn documentation_copied_linked_or_included_is_read_whole() {
    let prose_write = "Run this, then echo bin >> \"$GITHUB_PATH\".\n";
    let doc = ("docs/x.md", prose_write);
    for step in [
        "cp docs/x.md tools/y.sh && sh tools/y.sh",
        "cat docs/x.md > tools/y.sh; sh tools/y.sh",
        "ln -sf ../docs/x.md tools/r.sh; sh tools/r.sh",
        "chmod +x docs/x.md && ./docs/x.md",
        "awk -f docs/x.md input",
        "MAKEFILES=docs/x.md make s",
        "bash -s < docs/x.md  # note",
        "bash -c \"$(cat docs/x.md)\"",
    ] {
        assert!(always_runs(step, &[doc]), "{step}");
    }
    let include = "include docs/x.md\ns:\n\techo x\n";
    assert!(always_runs("make s", &[doc, ("Makefile", include)]));
    let import = "import 'docs/x.md'\ns:\n  echo x\n";
    assert!(always_runs("just s", &[doc, ("justfile", import)]));
    // Only read by a script: the job still skips.
    let reads = "#!/bin/sh\ngrep -q x docs/x.md && wc -l < docs/x.md\n";
    assert!(!always_runs("sh tools/a.sh", &[doc, ("tools/a.sh", reads)]));
}
