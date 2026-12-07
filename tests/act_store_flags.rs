//! `cigen plan --github-decide` and `cigen record` under `act` (#323): `ACT` is matched without
//! case, as the generated `env.ACT != 'true'` compares, and the flags are still checked. The
//! store's URL is a closed port, so a run that tried to reach it would say so.

mod support;

const CLOSED: &str = "http://127.0.0.1:9";

fn cigen(act: &str, dir: &std::path::Path) -> assert_cmd::Command {
    let mut command = support::cigen();
    command
        .current_dir(dir)
        .env("ACT", act)
        .env("GITHUB_OUTPUT", dir.join("output"))
        .env_remove("GITHUB_STEP_SUMMARY");
    command
}

#[test]
fn act_in_any_case_reads_and_records_nothing() {
    for act in ["true", "TRUE", "True"] {
        let dir = tempfile::tempdir().unwrap();
        let plan = cigen(act, dir.path())
            .args(["plan", "--github-decide", "--github-job", "test"])
            .args(["--store-url", CLOSED, "--hash", "test=abc"])
            .output()
            .unwrap();
        assert!(plan.status.success(), "{act}: {plan:?}");
        let said = String::from_utf8_lossy(&plan.stdout);
        assert!(
            said.contains("under act, the pass store isn't read"),
            "{act}: {said}"
        );
        let output = std::fs::read_to_string(dir.path().join("output")).unwrap();
        assert!(output.contains("plan_test=run"), "{act}: {output}");

        let record = cigen(act, dir.path())
            .args(["record", "--store-url", CLOSED, "--job", "test=abc"])
            .output()
            .unwrap();
        assert!(record.status.success(), "{act}: {record:?}");
        let said = String::from_utf8_lossy(&record.stdout);
        assert!(
            said.contains("under act, nothing is recorded"),
            "{act}: {said}"
        );
    }
}

#[test]
fn a_malformed_hash_is_refused_under_act_too() {
    let dir = tempfile::tempdir().unwrap();
    let output = cigen("true", dir.path())
        .args(["plan", "--github-decide", "--github-job", "test"])
        .args(["--store-url", CLOSED, "--hash", "no-equals-sign"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("`--hash no-equals-sign` should be `<name>=<value>`"),
        "{error}"
    );
}

#[test]
fn act_set_to_anything_else_isnt_act() {
    let dir = tempfile::tempdir().unwrap();
    let output = cigen("false", dir.path())
        .args(["record", "--store-url", CLOSED, "--job", "test=abc"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(!said.contains("under act"), "{said}");
}
