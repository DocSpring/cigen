//! A long replay says how far it has got on stderr, and writes each commit's result as it
//! finishes with `--records` (#383).

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{report, run};
use support::replay_history::{DAY, START, config, job};

fn commits(count: i64) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("github", "", &job("test", "")))
        .write("src/lib.rs", "v1");
    repo.commit_at("c1", START);
    for n in 2..=count {
        repo.write("README.md", &format!("v{n}"));
        repo.commit_at(&format!("c{n}"), START + n * DAY);
    }
    repo
}

#[test]
fn progress_goes_to_stderr_every_ten_commits() {
    let repo = commits(25);
    let output = run(repo.path(), &["--last", "25"], &[]);
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    for done in [10, 20] {
        assert!(
            stderr.contains(&format!("Replayed {done} of 25 commits in ")),
            "{stderr}"
        );
    }
    assert!(stderr.contains(" left"), "{stderr}");
    // Nothing once it's done: the report says the rest.
    assert!(!stderr.contains("Replayed 25 of 25"), "{stderr}");
    serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("stdout is still the JSON");
}

#[test]
fn records_hold_each_commit_as_the_report_does() {
    let repo = commits(4);
    let records = repo.path().join("out").join("records.jsonl");
    std::fs::create_dir_all(records.parent().unwrap()).unwrap();
    let records_arg = records.to_str().unwrap();
    let report = report(repo.path(), &["--last", "4", "--records", records_arg], &[]);
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&records)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(&serde_json::Value::from(lines), &report["commits"]);
    assert!(report.get("interrupted").is_none(), "{report}");

    // A file it can't write is an error before anything is replayed.
    let output = run(
        repo.path(),
        &["--last", "4", "--records", "no/such/dir/r.jsonl"],
        &[],
    );
    assert!(!output.status.success());
    let message = support::replay::error_message(&output);
    assert!(
        message.contains("can't write the records file"),
        "{message}"
    );
}
