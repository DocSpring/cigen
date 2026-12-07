//! `cigen plan --circleci-continue` on configs its name model doesn't cover: it plans what it
//! can prove compiles and means the same, and continues with the config unchanged otherwise.

use crate::support;

use serde_yaml::Value;
use std::path::Path;

/// Plans `main` with `passed` (job, file contents) and, when given, `hashes` (job, hash).
/// Returns the planned text and the log.
fn plan(main: &str, passed: &[(&str, &str)], hashes: Option<&[(&str, &str)]>) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(path.join("main.yml"), main).unwrap();
    write_files(&path.join("passed"), passed);
    let mut args = vec![
        "plan",
        "--circleci-continue",
        "main.yml",
        "--passed",
        "passed",
        "--output",
        "planned.yml",
    ];
    if let Some(hashes) = hashes {
        write_files(&path.join("hashes"), hashes);
        args.extend(["--hash-dir", "hashes"]);
    }
    let output = support::cigen()
        .current_dir(path)
        .args(&args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(path.join("planned.yml")).unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (text, log)
}

fn write_files(dir: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, contents) in files {
        std::fs::write(dir.join(name), contents).unwrap();
    }
}

/// The names of the entries in `workflow`, in order.
fn entries(text: &str, workflow: &str) -> Vec<String> {
    let config: Value = serde_yaml::from_str(text).unwrap();
    config["workflows"][workflow]["jobs"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|entry| match entry {
            Value::String(name) => name.clone(),
            Value::Mapping(map) => map.keys().next().unwrap().as_str().unwrap().to_string(),
            other => panic!("{other:?}"),
        })
        .collect()
}

const JOBS: &str = "jobs:\n  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  test: { docker: [{ image: cimg/base:current }], steps: [{ run: make test }] }\n  deploy: { docker: [{ image: cimg/base:current }], steps: [{ run: make deploy }] }\n";

fn config(workflows: &str) -> String {
    format!("version: 2.1\n{JOBS}workflows:\n{workflows}")
}

#[test]
fn merge_keys_count_as_requires() {
    let main = config(
        "  ci:\n    jobs:\n      - build\n      - test: &needs_build\n          requires: [build]\n      - deploy:\n          <<: *needs_build\n",
    );
    let (text, log) = plan(&main, &[("build", ""), ("test", "")], None);
    assert_eq!(entries(&text, "ci"), ["build", "deploy"], "{log}\n{text}");
}

#[test]
fn a_matrix_entry_leaves_the_config_unchanged() {
    let main = config(
        "  ci:\n    jobs:\n      - build:\n          matrix: { alias: builds, parameters: { os: [a, b] } }\n      - test: { requires: [builds] }\n",
    );
    let (text, log) = plan(&main, &[("build", "")], None);
    assert_eq!(text, main, "{log}");
    assert!(log.contains("matrix"), "{log}");
}

#[test]
fn a_requires_it_cant_resolve_leaves_the_config_unchanged() {
    // `test` requires the entry by its job, not its name: the planned config must still compile.
    let main = config(
        "  ci:\n    jobs:\n      - build: { name: compile }\n      - test: { requires: [build] }\n",
    );
    let (text, log) = plan(&main, &[("compile", "")], None);
    assert_eq!(text, main, "{log}");
    assert!(log.contains("isn't in the planned workflow"), "{log}");
}

#[test]
fn values_in_jobs_that_run_keep_their_meaning() {
    let main = format!(
        "version: 2.1\n{JOBS}  slow:\n    docker: [{{ image: cimg/base:current }}]\n    environment: {{ RUN_SLOW: \"yes\", TIMEOUT: \"1:20\", SIZE: \"1_000\", FLAG: \"off\" }}\n    steps: [{{ run: make slow }}]\nworkflows:\n  ci:\n    jobs: [build, slow]\n"
    );
    let (text, log) = plan(&main, &[("build", "")], None);
    let planned: serde_json::Value = serde_json::from_str(&text).expect("the plan is JSON");
    let env = &planned["jobs"]["slow"]["environment"];
    assert_eq!(env["RUN_SLOW"], "yes", "{log}\n{text}");
    assert_eq!(env["TIMEOUT"], "1:20", "{log}\n{text}");
    assert_eq!(env["SIZE"], "1_000", "{log}\n{text}");
    assert_eq!(env["FLAG"], "off", "{log}\n{text}");
}

#[test]
fn one_name_for_different_jobs_in_two_workflows_leaves_the_config_unchanged() {
    let main =
        config("  linux:\n    jobs: [build]\n  mac:\n    jobs:\n      - deploy: { name: build }\n");
    let (text, log) = plan(&main, &[("build", "")], None);
    assert_eq!(text, main, "{log}");
    assert!(log.contains("both have a job named `build`"), "{log}");

    // The same job in both workflows is one job with one hash, so its pass counts for both.
    let main = config("  linux:\n    jobs: [build, test]\n  mac:\n    jobs: [build, deploy]\n");
    let (text, log) = plan(&main, &[("build", "")], None);
    assert_eq!(entries(&text, "linux"), ["test"], "{log}");
    assert_eq!(entries(&text, "mac"), ["deploy"], "{log}");
}

#[test]
fn an_approval_with_nothing_left_after_it_goes_too() {
    let main = config(
        "  ci:\n    jobs:\n      - build\n      - hold: { type: approval, requires: [build] }\n      - deploy: { requires: [hold] }\n",
    );
    let (text, log) = plan(&main, &[("deploy", "")], None);
    assert_eq!(entries(&text, "ci"), ["build"], "{log}\n{text}");
    assert!(log.contains("leaving out hold"), "{log}");

    let (text, log) = plan(&main, &[("build", "")], None);
    assert_eq!(
        entries(&text, "ci"),
        ["build", "hold", "deploy"],
        "deploy runs, so hold and build stay: {log}"
    );
}

#[test]
fn with_hashes_a_pass_counts_only_for_the_jobs_current_hash() {
    let main = config("  ci:\n    jobs: [build, test]\n");
    let hashes: &[(&str, &str)] = &[("build", "aaa\n"), ("test", "bbb\n")];
    let (text, log) = plan(
        &main,
        &[("build", "aaa\n"), ("test", "old\n")],
        Some(hashes),
    );
    assert_eq!(entries(&text, "ci"), ["test"], "{log}\n{text}");
    assert!(log.contains("isn't for its current hash"), "{log}");
}

#[test]
fn a_job_named_like_a_gate_keeps_the_jobs_it_requires() {
    // `cigen_gate_smoke` isn't a gate: no workflow `smoke`, no CIGEN_GATE_JOBS. It needs build.
    let main = format!(
        "version: 2.1\n{JOBS}  cigen_gate_smoke: {{ docker: [{{ image: cimg/base:current }}], steps: [{{ run: make smoke }}] }}\nworkflows:\n  ci:\n    jobs:\n      - build\n      - cigen_gate_smoke: {{ requires: [build] }}\n      - test\n"
    );
    let (text, log) = plan(&main, &[("build", ""), ("test", "")], None);
    assert_eq!(
        entries(&text, "ci"),
        ["build", "cigen_gate_smoke"],
        "build stays for the job that needs it: {log}\n{text}"
    );
}

#[test]
fn unquoted_values_yaml_1_1_reads_differently_leave_the_config_unchanged() {
    // CircleCI reads `no` as false and `1_000` as 1000; rewritten from YAML 1.2 they'd be the
    // strings "no" and "1_000", and the boolean parameter wouldn't compile.
    let main = format!(
        "version: 2.1\nparameters:\n  slow: {{ type: boolean, default: no }}\n{JOBS}workflows:\n  ci:\n    jobs: [build, test]\n"
    );
    let (text, log) = plan(&main, &[("build", "")], None);
    assert_eq!(text, main, "{log}");
    assert!(log.contains("`no` (line 3)"), "{log}");

    let quoted = main.replace("default: no", "default: false");
    let (text, log) = plan(&quoted, &[("build", "")], None);
    assert_eq!(entries(&text, "ci"), ["test"], "{log}\n{text}");
}

/// `build` with a recorder, `cigen_record_build`, that requires it; `test` too.
fn with_recorder(env: &str) -> String {
    format!(
        "version: 2.1\n{JOBS}  cigen_record_build: {{ docker: [{{ image: cimg/base:current }}], environment: {{ {env} }}, steps: [{{ run: record }}] }}\nworkflows:\n  ci:\n    jobs:\n      - build\n      - cigen_record_build: {{ requires: [build] }}\n      - test\n"
    )
}

#[test]
fn a_recorder_leaves_with_its_job_and_never_keeps_it() {
    let main = with_recorder("CIGEN_RECORDS: build");
    let (text, log) = plan(&main, &[("build", "")], None);
    assert_eq!(entries(&text, "ci"), ["test"], "{log}\n{text}");
    assert!(log.contains("skipping build"), "{log}");

    let (text, log) = plan(&main, &[("test", "")], None);
    assert_eq!(
        entries(&text, "ci"),
        ["build", "cigen_record_build"],
        "a job that runs keeps its recorder: {log}\n{text}"
    );
}

#[test]
fn a_job_named_like_a_recorder_keeps_the_jobs_it_requires() {
    // No CIGEN_RECORDS (or one naming another job): it's the user's job, and it needs build.
    for env in ["OTHER: x", "CIGEN_RECORDS: test"] {
        let (text, log) = plan(&with_recorder(env), &[("build", "")], None);
        assert_eq!(
            entries(&text, "ci"),
            ["build", "cigen_record_build", "test"],
            "{log}\n{text}"
        );
    }
}
