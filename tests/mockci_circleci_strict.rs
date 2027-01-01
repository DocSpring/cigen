//! What mockci's CircleCI mode refuses: config it doesn't model, and paths that would reach the
//! host, since steps run there.

mod support;

use cigen_mockci::Simulator;
use support::circleci::{cache_config, push_to, repo_with};

/// The error mockci gives for `config`, or a panic if the pipeline ran.
fn error_for(config: &str) -> String {
    let (repo, sha) = repo_with(config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("PROJECT_SALT", "salt");
    match sim.run_circleci(&push_to("main", &sha)) {
        Ok(report) => panic!("expected an error, but the pipeline ran:\n{report}"),
        Err(error) => format!("{error:#}"),
    }
}

/// A job with `steps` (YAML lines indented for a job's steps list) and `extra` job keys.
fn job(extra: &str, steps: &str) -> String {
    format!(
        "version: 2.1\njobs:\n  only:\n    docker: [{{ image: cimg/base:current }}]\n{extra}    steps:\n{steps}workflows:\n  ci:\n    jobs: [only]\n"
    )
}

#[test]
fn config_mockci_doesnt_model_is_an_error() {
    let cases = [
        (
            "version: 2.1\nexecutors: {}\n".to_string(),
            "unknown top-level key `executors`",
        ),
        (
            "version: 2.1\norbs:\n  node: circleci/node@1.0.0\n".to_string(),
            "mockci runs only",
        ),
        (
            job("", "      - run: echo\n")
                .replace("jobs: [only]", "jobs: [{ only: { serial-group: x } }]"),
            "unknown workflow job key `serial-group`",
        ),
    ];
    for (config, expected) in cases {
        let error = error_for(&config);
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn paths_that_would_reach_the_host_are_errors() {
    let save = |path: &str| {
        cache_config("['a']", "a")
            .replace("cat lock", "echo value")
            .replace("[~/stored]", &format!("[{path}]"))
    };
    let cases = [
        (save("/var/stored"), "/var/stored"),
        (save("~/../stored"), "can't use `..`"),
        (
            job("", "      - checkout: { path: ../outside }\n"),
            "can't use `..`",
        ),
        (
            job(
                "",
                "      - run: { command: pwd, working_directory: /etc }\n",
            ),
            "`/etc`",
        ),
        (
            job(
                "    working_directory: ~/../outside\n",
                "      - run: pwd\n",
            ),
            "can't use `..`",
        ),
        (
            job(
                "",
                "      - restore_cache: { key: 'k-{{ checksum \"../x\" }}' }\n",
            ),
            "can't use `..`",
        ),
        (
            job(
                "",
                "      - restore_cache: { key: 'k-{{ checksum \"/etc/hosts\" }}' }\n",
            ),
            "`/etc/hosts`",
        ),
    ];
    for (config, expected) in cases {
        let error = error_for(&config);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn a_continuation_cant_read_a_host_file() {
    let config = |path: &str| {
        format!(
            "version: 2.1\nsetup: true\norbs:\n  continuation: circleci/continuation@1.0.0\njobs:\n  setup:\n    docker: [{{ image: cimg/base:current }}]\n    steps:\n      - continuation/continue:\n          configuration_path: {path}\nworkflows:\n  setup:\n    jobs: [setup]\n"
        )
    };
    for path in ["/etc/hosts", "../../outside.yml"] {
        let error = error_for(&config(path));
        assert!(error.contains(path), "{error}");
    }
}

/// `.Environment` sees CircleCI's variables and the project's (`runner_env` here), not the job's
/// or the image's `environment:`, which CircleCI renders as `<no value>`.
#[test]
fn environment_in_a_cache_key_is_only_circleci_and_project_variables() {
    let key = |name: &str| {
        format!("      - restore_cache: {{ key: 'k-{{{{ .Environment.{name} }}}}' }}\n")
    };
    let job_env = "    environment: { JOB_LEVEL: x }\n";
    for name in ["JOB_LEVEL", "UNSET"] {
        let error = error_for(&job(job_env, &key(name)));
        assert!(error.contains("<no value>"), "{name}: {error}");
    }
    for name in ["CIRCLE_BRANCH", "PROJECT_SALT"] {
        let (repo, sha) = repo_with(&job(job_env, &key(name)));
        let mut sim = Simulator::new(repo.path()).unwrap();
        sim.runner_env("PROJECT_SALT", "salt");
        let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
        let expected = if name == "CIRCLE_BRANCH" {
            "k-main"
        } else {
            "k-salt"
        };
        assert_eq!(report.job("only").cache_events[0].key, expected, "{report}");
    }
}

/// cigen's generated CircleCI cache keys never use `.Environment`: mockci can't tell whether a
/// variable would render on CircleCI, and one that doesn't makes a constant key.
#[test]
fn generated_circleci_config_uses_no_environment_in_keys() {
    for fixture in std::fs::read_dir(support::repo_root().join("integration_tests")).unwrap() {
        let dir = fixture.unwrap().path().join(".circleci");
        for file in std::fs::read_dir(&dir).into_iter().flatten() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!text.contains(".Environment."), "{}", path.display());
        }
    }
}

/// A directory in the host's own `/tmp` (not `TMPDIR`), deleted when dropped, even when the test
/// fails first.
fn host_tmp(prefix: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in("/tmp")
        .unwrap();
    let path = dir.path().display().to_string();
    (dir, path)
}

/// A step that writes a literal `/tmp` path reaches the host's `/tmp`; saving that path from
/// the job's own `/tmp` would silently find nothing, so it's an error that names the fix.
#[test]
fn saving_a_tmp_path_a_step_wrote_on_the_host_is_an_error() {
    let (_dir, host) = host_tmp("mockci-host-");
    let steps = format!(
        "      - run: mkdir -p {host}/sub && touch {host}/sub/x\n      - save_cache: {{ key: k, paths: [{host}/sub] }}\n"
    );
    let error = error_for(&job("", &steps));
    assert!(error.contains("${MOCKCI_TMP:-/tmp}"), "{error}");
}

/// A host `/tmp` path that was there before the job started isn't the job's doing: saving it
/// finds nothing, as on CircleCI.
#[test]
fn a_host_tmp_path_older_than_the_job_is_not_blamed_on_it() {
    let (_dir, host) = host_tmp("mockci-stale-");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::open(&host)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let config = job(
        "",
        &format!("      - save_cache: {{ key: k, paths: [{host}] }}\n"),
    );
    let (repo, sha) = repo_with(&config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let log: String = report
        .job("only")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect();
    assert!(log.contains("No files to save for key: k"), "{report}");
}

/// A write deep inside an old host directory changes only its own parent's time, so the check
/// looks at the newest change anywhere under the path.
#[test]
fn a_write_deep_inside_an_old_host_tmp_directory_is_still_blamed() {
    let (_dir, host) = host_tmp("mockci-deep-");
    std::fs::create_dir_all(format!("{host}/sub")).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for dir in [host.clone(), format!("{host}/sub")] {
        std::fs::File::open(&dir)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    let steps = format!(
        "      - run: touch {host}/sub/x\n      - save_cache: {{ key: k, paths: [{host}] }}\n"
    );
    let error = error_for(&job("", &steps));
    assert!(error.contains("${MOCKCI_TMP:-/tmp}"), "{error}");
}

/// "If filters exclude all dependencies of a job, that job doesn't execute either", and that
/// carries on down the workflow. A job with one requirement left still runs.
#[test]
fn a_job_whose_requirements_the_filters_all_leave_out_doesnt_run() {
    let config = "version: 2.1\njobs:\n  only:\n    docker: [{ image: cimg/base:current }]\n    steps: [{ run: \"true\" }]\nworkflows:\n  ci:\n    jobs:\n      - only: { name: release, filters: { branches: { only: release } } }\n      - only: { name: plain }\n      - only: { name: after-release, requires: [release] }\n      - only: { name: after-that, requires: [after-release] }\n      - only: { name: after-both, requires: [release, plain] }\n";
    let (repo, sha) = repo_with(config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let jobs = &report.workflows["ci"].jobs;
    assert!(!jobs.contains_key("after-release"), "{report}");
    assert!(!jobs.contains_key("after-that"), "{report}");
    assert!(report.ran("after-both"), "{report}");
}
