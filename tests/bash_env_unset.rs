//! #801: a step that writes a fixed `unset` line to `$BASH_ENV`
//! (`echo "unset NODE_ENV APP_ENV" >> "${BASH_ENV}"`) leaves the job skipping, as a harmless
//! `export` line does. Unsetting a name that changes what later steps run or where they look
//! (`PATH`, `BASH_ENV`, `LD_PRELOAD`) is refused, so the job always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen hash --job test` for a job whose first step is `line`, then `make`, with any warning.
fn hash(line: &str) -> (String, String) {
    let repo = FixtureRepo::new();
    let line = line.replace('\'', "''");
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: '{line}'\n          - run: make\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn a_fixed_unset_line_leaves_the_job_skipping() {
    for line in [
        "echo \"unset NODE_ENV APP_ENV DATABASE_URL\" >> \"${BASH_ENV}\"",
        "echo 'unset -v NODE_ENV' >> \"$BASH_ENV\"",
    ] {
        let (first, warning) = hash(line);
        assert!(!warning.contains("warning"), "{line}: {warning}");
        assert_eq!(first, hash(line).0, "{line}");
    }
}

#[test]
fn unsetting_a_guarded_name_makes_the_job_always_run() {
    for line in [
        "echo 'unset PATH' >> \"$BASH_ENV\"",
        "echo 'unset NODE_ENV BASH_ENV' >> \"$BASH_ENV\"",
        "echo 'unset LD_PRELOAD' >> \"$BASH_ENV\"",
        "echo 'unset -f make' >> \"$BASH_ENV\"",
    ] {
        let (first, warning) = hash(line);
        assert!(warning.contains("warning"), "{line}");
        assert_ne!(first, hash(line).0, "{line}");
    }
}
