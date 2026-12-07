//! `cigen hash --unit-output`: an entry of GitHub's own matrix writes the job's unit hash, the one
//! `cigen hash` without an entry prints (what the planner looks up and the gate records), and
//! that hash is neither an entry's nor the job's without its matrix.

mod support;

use support::fixture_repo::FixtureRepo;

fn fixture(job: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/tests.yml", job)
        .write("src/check.sh", "echo checked\n");
    repo.commit("fixture");
    repo
}

const MATRIX_JOB: &str = "image: ubuntu-latest\ninputs: ['src/**']\ngithub:\n  strategy:\n    matrix:\n      shard: [a, b]\nsteps:\n  - run: sh src/check.sh\n";

/// `cigen hash --job tests` with `args`, its stdout's lines.
fn hash(repo: &FixtureRepo, args: &[&str]) -> Vec<String> {
    let mut command = assert_cmd::Command::cargo_bin("cigen").unwrap();
    command.current_dir(repo.path()).env_remove("GITHUB_OUTPUT");
    // On GitHub Actions the checkout guard would check the fixture as the run's checkout.
    for name in support::inherited_to_drop(&[]) {
        command.env_remove(name);
    }
    let output = command
        .args(["hash", "--job", "tests"])
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.lines().map(str::to_string).collect()
}

#[test]
fn an_entry_writes_the_unit_hash_the_planner_computes() {
    let repo = fixture(MATRIX_JOB);
    let unit = hash(&repo, &[]).pop().unwrap();
    let entry = hash(
        &repo,
        &["--matrix", r#"{"shard":"a"}"#, "--unit-output", "unit_hash"],
    );
    assert_eq!(entry[0], format!("unit_hash={unit}"), "{entry:?}");
    assert_ne!(entry[1], unit, "an entry's hash must be its own");

    // The same job without a matrix hashes differently from the unit.
    let plain = fixture(&MATRIX_JOB.replace(
        "github:\n  strategy:\n    matrix:\n      shard: [a, b]\n",
        "",
    ));
    assert_ne!(hash(&plain, &[]).pop().unwrap(), unit);

    // The unit hash moves with the job's input.
    repo.write("src/check.sh", "echo checked again\n");
    repo.commit("change the input");
    assert_ne!(hash(&repo, &[]).pop().unwrap(), unit);
}

#[test]
fn expect_unit_compares_the_unit_hash() {
    let repo = fixture(MATRIX_JOB);
    let unit = hash(&repo, &[]).pop().unwrap();
    let entry = ["--matrix", r#"{"shard":"a"}"#, "--unit-output", "unit_hash"];
    let quiet = hash(&repo, &[&entry[..], &["--expect-unit", &unit]].concat());
    assert!(
        !quiet.iter().any(|line| line.contains("differs")),
        "{quiet:?}"
    );
    let wrong = "0".repeat(64);
    let warned = hash(&repo, &[&entry[..], &["--expect-unit", &wrong]].concat());
    assert!(
        warned.iter().any(|line| line.contains("differs")),
        "{warned:?}"
    );
}

/// The unit hash covers the whole `strategy` block as written: each axis and value, `include`,
/// `exclude`, and `fail-fast` and `max-parallel` too (which change which entries run at once,
/// not what an entry does: hashing the block whole leaves no part out by mistake).
#[test]
fn every_part_of_the_strategy_moves_the_unit_hash() {
    let base = "strategy:\n    matrix:\n      shard: [a, b]\n";
    let unit = |strategy: &str| {
        let repo = fixture(&MATRIX_JOB.replace(base, strategy));
        hash(&repo, &[]).pop().unwrap()
    };
    let original = unit(base);
    for (what, strategy) in [
        ("a value", "strategy:\n    matrix:\n      shard: [a, c]\n"),
        (
            "an added value",
            "strategy:\n    matrix:\n      shard: [a, b, c]\n",
        ),
        (
            "an axis",
            "strategy:\n    matrix:\n      shard: [a, b]\n      os: [linux]\n",
        ),
        (
            "an include",
            "strategy:\n    matrix:\n      shard: [a, b]\n      include:\n        - { shard: a, extra: x }\n",
        ),
        (
            "an exclude",
            "strategy:\n    matrix:\n      shard: [a, b]\n      exclude:\n        - { shard: b }\n",
        ),
        (
            "fail-fast",
            "strategy:\n    fail-fast: false\n    matrix:\n      shard: [a, b]\n",
        ),
        (
            "max-parallel",
            "strategy:\n    max-parallel: 1\n    matrix:\n      shard: [a, b]\n",
        ),
    ] {
        assert_ne!(
            unit(strategy),
            original,
            "{what} left the unit hash as it was"
        );
    }
}

/// A number and the same digits as a string are different values in the matrix (`toJSON(matrix)`,
/// which each entry's step reads, writes `1` and `"1"`), so they hash apart.
#[test]
fn a_number_and_a_string_of_its_digits_hash_apart() {
    let unit = |values: &str| {
        let strategy = format!("strategy:\n    matrix:\n      shard: {values}\n");
        let repo = fixture(
            &MATRIX_JOB.replace("strategy:\n    matrix:\n      shard: [a, b]\n", &strategy),
        );
        hash(&repo, &[]).pop().unwrap()
    };
    assert_ne!(unit("[1, 2]"), unit("['1', '2']"));
}
