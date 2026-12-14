//! A job under `skip: planner` whose GitHub matrix runs on Linux and Windows is split into a job
//! per entry (`cigen::config::split_matrix`): each keeps the check name GitHub gave its entry,
//! the jobs that need it need every part, and the planner skips each part on its own. A matrix
//! the split would change for the workflow stays whole, and `generate` says why.

mod support;

use cigen_mockci::{Outcome, RunReport};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// `test` on a GitHub matrix of Linux and Windows, with `extra` in its `github:` block, and
/// `report`, which needs it, with `report_extra`.
fn fixture(extra: &str, report_extra: &str) -> FixtureRepo {
    with_report(
        extra,
        &format!(
            "      report:\n        image: ubuntu-latest\n        needs: [test]\n        \
             inputs: ['src/**']\n{report_extra}        steps:\n          \
             - run: {{ name: Report, command: echo done }}\n"
        ),
    )
}

/// `test` alone, or with the jobs `report` gives.
fn with_report(extra: &str, report: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             test:\n        image: ${{{{ matrix.os }}}}\n        inputs: ['src/**']\n        \
             github:\n          strategy:\n            fail-fast: false\n            matrix:\n              \
             os: [ubuntu-latest, windows-latest]\n{extra}        steps:\n          \
             - run: {{ name: Test, command: 'sh src/test.sh ${{{{ matrix.os }}}}', shell: bash }}\n{report}"
        ),
    )
    // The Windows part fails until `src/windows-ok` exists.
    .write(
        "src/test.sh",
        "[ \"$1\" != windows-latest ] || [ -f src/windows-ok ]\n",
    )
    .write("src/data.txt", "one\n");
    repo
}

fn workflow(repo: &FixtureRepo) -> Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()).unwrap()
}

fn generate_stderr(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn each_entry_becomes_a_job_with_its_check_name() {
    let repo = fixture("", "");
    let stderr = generate_stderr(&repo);
    assert!(!stderr.contains("GitHub's own matrix"), "{stderr}");
    let workflow = workflow(&repo);
    let jobs = &workflow["jobs"];
    assert!(jobs.get("test").is_none(), "{jobs:?}");
    for (id, name) in [
        ("test-ubuntu-latest", "test (ubuntu-latest)"),
        ("test-windows-latest", "test (windows-latest)"),
    ] {
        let job = &jobs[id];
        assert_eq!(job["name"].as_str(), Some(name), "{job:?}");
        assert!(job.get("strategy").is_none(), "{job:?}");
    }
    let needs: Vec<&str> = jobs["report"]["needs"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        needs.contains(&"test-ubuntu-latest") && needs.contains(&"test-windows-latest"),
        "{needs:?}"
    );
}

/// A written name is kept as GitHub evaluates it, with the entry's values filled in.
#[test]
fn a_written_name_is_filled_in_for_each_part() {
    let repo = fixture("          name: Test on ${{ matrix.os }}\n", "");
    generate_stderr(&repo);
    let jobs = &workflow(&repo)["jobs"];
    assert_eq!(
        jobs["test-windows-latest"]["name"].as_str(),
        Some("Test on windows-latest")
    );
}

fn part(run: &RunReport, id: &str) -> bool {
    let job = run.job(id);
    match job.result {
        Outcome::Skipped => {
            assert!(job.steps.is_empty(), "a skipped part got a runner\n{run}");
            false
        }
        _ => !job.steps.is_empty(),
    }
}

/// Each part skips on its own pass: the Linux part's pass never skips the Windows part, which
/// failed, and a changed input runs both. (With no job that needs them: a running dependent runs
/// every part it needs.)
#[test]
fn the_planner_skips_each_part_on_its_own_pass() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = with_report("", "");
    repo.generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let ran = run(&mut sim, &push(&first));
    assert!(part(&ran, "test-ubuntu-latest"), "{ran}");
    assert!(part(&ran, "test-windows-latest"), "{ran}");
    assert_eq!(
        ran.job("test-windows-latest").result,
        Outcome::Failure,
        "{ran}"
    );

    let again = run(&mut sim, &push(&first));
    assert!(!part(&again, "test-ubuntu-latest"), "{again}");
    assert!(part(&again, "test-windows-latest"), "{again}");

    repo.write("src/windows-ok", "");
    let fixed = repo.commit("fix windows");
    let after = run(&mut sim, &push(&fixed));
    green(&after);
    assert!(part(&after, "test-ubuntu-latest"), "{after}");
    assert!(part(&after, "test-windows-latest"), "{after}");

    let same = run(&mut sim, &push(&fixed));
    green(&same);
    assert!(!part(&same, "test-ubuntu-latest"), "{same}");
    assert!(!part(&same, "test-windows-latest"), "{same}");

    let changed = change(&repo, "src/data.txt", "two\n");
    let rerun = run(&mut sim, &push(&changed));
    green(&rerun);
    assert!(part(&rerun, "test-ubuntu-latest"), "{rerun}");
    assert!(part(&rerun, "test-windows-latest"), "{rerun}");
}

/// What a job per entry can't give as the matrix did leaves the matrix whole, and the warning
/// says why.
#[test]
fn a_matrix_the_split_would_change_stays_whole() {
    const MATRIX: &str = "Write it as a cigen `matrix:` instead";
    const GATE: &str = "Let `cigen_gate` stand in for a job that checks every need's result, or move `test` to `report`'s `after`";
    for (extra, report_extra, reason, fix) in [
        (
            "            max-parallel: 1\n",
            "",
            "its `strategy` sets `max-parallel`",
            MATRIX,
        ),
        (
            "          outputs:\n            v: x\n",
            "",
            "it has `outputs`",
            MATRIX,
        ),
        (
            "",
            "        github:\n          if: needs.test.result == 'success'\n",
            "`report` reads its `needs` context",
            GATE,
        ),
        (
            "",
            "        github:\n          if: contains(toJSON(needs), 'failure')\n",
            "`report` reads its `needs` context",
            GATE,
        ),
        // An alls-green check written with spaces, and a read by name with them.
        (
            "",
            "        github:\n          if: always() && !contains(toJSON( needs ), 'failure')\n",
            "`report` reads its `needs` context",
            GATE,
        ),
        (
            "",
            "        github:\n          if: needs . test . result == 'success'\n",
            "`report` reads its `needs` context",
            GATE,
        ),
        // A `}}` inside a string literal doesn't end the expression.
        (
            "",
            "        env:\n          R: \"${{ format('{0}}}', needs.test.result) }}\"\n",
            "`report` reads its `needs` context",
            GATE,
        ),
        // `3.12` and `3_12` would both be generated as `test-3_12-…`.
        (
            "              v: ['3.12', '3_12']\n",
            "",
            "two of its entries would get the same job id",
            MATRIX,
        ),
        // The added entry shows `v` and `os`, the others `os` alone.
        (
            "              include:\n                - { v: '1', os: macos-latest }\n",
            "",
            "its entries show different matrix keys",
            MATRIX,
        ),
    ] {
        let repo = fixture(extra, report_extra);
        let stderr = generate_stderr(&repo);
        assert!(
            stderr.contains(&format!("but not this one: {reason}")) && stderr.contains(fix),
            "{extra}{report_extra}\n{stderr}"
        );
        assert!(workflow(&repo)["jobs"].get("test").is_some());
    }
}

/// What reads only another need, and a name with an expression, leave the split alone.
#[test]
fn a_sibling_read_or_a_written_name_still_splits() {
    // `report` reads `test-mypy`'s result, not `test`'s.
    let sibling = with_report(
        "",
        "      test-mypy:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        \
         steps:\n          - run: { name: Mypy, command: echo mypy }\n      \
         report:\n        image: ubuntu-latest\n        needs: [test, test-mypy]\n        \
         inputs: ['src/**']\n        github:\n          if: needs.test-mypy.result == 'success'\n        \
         steps:\n          - run: { name: Report, command: echo done }\n",
    );
    // GitHub appends nothing to a name with an expression, so the entries' shown keys don't matter.
    let named = fixture(
        "              include:\n                - { v: '1', os: macos-latest }\n          \
         name: Test on ${{ matrix.os }}\n",
        "",
    );
    for repo in [sibling, named] {
        let stderr = generate_stderr(&repo);
        assert!(!stderr.contains("but not this one"), "{stderr}");
        let jobs = &workflow(&repo)["jobs"];
        assert!(jobs.get("test").is_none(), "{jobs:?}");
        assert!(jobs.get("test-ubuntu-latest").is_some(), "{jobs:?}");
    }
}

/// A part with a step the whole matrix never showed cigen leaves it whole: on Windows a `run:`
/// with no `shell` is a PowerShell script, which strict inputs refuse when it has two commands.
/// Generating still works, as it did before the split.
#[test]
fn a_part_with_a_step_cigen_cant_read_leaves_the_matrix_whole() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         test:\n        image: ${{ matrix.os }}\n        inputs: ['src/**']\n        \
         github:\n          strategy:\n            matrix:\n              \
         os: [ubuntu-latest, windows-latest]\n        steps:\n          \
         - run: \"echo one\\necho two\"\n",
    )
    .write("src/data.txt", "one\n");
    let stderr = generate_stderr(&repo);
    assert!(
        stderr.contains("but not this one: a part of it has a step cigen can't read")
            && stderr.contains("`shell: bash`")
            && !stderr.contains("Write it as a cigen `matrix:`"),
        "{stderr}"
    );
    assert!(workflow(&repo)["jobs"].get("test").is_some());
}
