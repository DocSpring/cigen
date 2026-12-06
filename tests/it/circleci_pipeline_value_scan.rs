//! Which CircleCI jobs the pipeline-value scanner plans, from the generated config: a value in
//! an image or a service's image goes into the hash step; `pipeline.number`, an orb step and a
//! job that needs one get no hash step; a pinned orb listed in `orbs_without_pipeline_values`
//! is planned, and moving its pin changes the job's hash; an unpinned one is a generate error.

use crate::support;

use support::fixture_repo::FixtureRepo;

/// The jobs as written to `.circleci/main.yml`, as YAML text.
fn main_job(repo: &FixtureRepo, job: &str) -> String {
    let main: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap(),
    )
    .unwrap();
    serde_yaml::to_string(&main["jobs"][job]).unwrap()
}

/// A value in an image or a service's image is planned, with the value in the hash step.
#[test]
fn a_job_whose_images_use_a_pipeline_value_hashes_it() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  parameters:\n    tag:\n      type: string\n      default: current\nservices:\n  db:\n    image: \"postgres:<< pipeline.parameters.tag >>\"\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/image.yml",
        "image: \"cimg/base:<< pipeline.parameters.tag >>\"\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo image\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/service.yml",
        "image: cimg/base:current\nservices: [db]\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo service\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["image", "service"] {
        let definition = main_job(&repo, job);
        assert!(
            definition.contains("--uses-pipeline-value")
                && definition.contains("pipeline.parameters.tag"),
            "{job}: {definition}"
        );
    }
}

/// What the scanner can't vouch for keeps the job always running (no hash step), and every
/// job that needs it.
#[test]
fn per_pipeline_values_unreadable_tags_and_orb_steps_always_run() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/number.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo << pipeline.number >>\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/orb.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/after.yml",
        "image: cimg/base:current\nneeds: orb\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo after\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/plain.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo plain\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["number", "orb", "after"] {
        let definition = main_job(&repo, job);
        assert!(!definition.contains("cigen hash"), "{job}: {definition}");
    }
    assert!(main_job(&repo, "plain").contains("cigen hash"));
}

#[test]
fn a_pinned_orb_listed_as_reading_no_pipeline_values_is_planned() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n  orbs_without_pipeline_values: [node]\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/orb.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    assert!(main_job(&repo, "orb").contains("cigen hash"));
}

#[test]
fn moving_a_listed_orbs_pin_changes_the_jobs_hash() {
    let hash = |pin: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!("provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@{pin}\n  orbs_without_pipeline_values: [node]\n"),
        )
        .write(
            ".cigen/workflows/ci/jobs/orb.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
        )
        .write("src/app.sh", "echo app\n");
        repo.commit("initial");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "orb"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_ne!(hash("5.2.0"), hash("5.3.0"));
}

#[test]
fn a_listed_orb_must_be_pinned_to_an_exact_version() {
    for orbs in [
        "  orbs:\n    node: circleci/node@5\n",
        "  orbs:\n    node: circleci/node@volatile\n",
        "",
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: circleci\ncircleci:\n{orbs}  orbs_without_pipeline_values: [node]\n"
            ),
        )
        .write(
            ".cigen/workflows/ci/jobs/orb.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
        );
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate", "--config", ".cigen"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{orbs}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("orbs_without_pipeline_values") && stderr.contains("node"),
            "{stderr}"
        );
    }
}

/// A config with `orbs:` (node unlisted unless `listed`) and these files, generated: the
/// `jobs/job.yml` definition as written to `main.yml`.
fn generated_job(circleci: &str, files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n    aws: circleci/aws-cli@4.1.0\n{circleci}"),
    )
    .write("src/app.sh", "echo app\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.generate();
    main_job(&repo, "job")
}

const JOB: &str = ".cigen/workflows/ci/jobs/job.yml";

/// What a case is, the `circleci:` lines it adds, and its files.
type Case = (
    &'static str,
    &'static str,
    Vec<(&'static str, &'static str)>,
);

/// An orb's step or executor reached any way at all makes the job always run, unless its orb is
/// listed and pinned: a step parameter holding it, a command running it, a `when` around it, or
/// the job's executor.
#[test]
fn an_unlisted_orbs_step_or_executor_anywhere_in_a_job_keeps_it_running() {
    let wrap = (
        ".cigen/commands/wrap.yml",
        "description: Wraps steps\nparameters:\n  inner:\n    type: steps\nsteps:\n  - steps: << parameters.inner >>\n",
    );
    let install = (
        ".cigen/commands/install.yml",
        "description: Installs\nsteps:\n  - node/install\n",
    );
    let cases: [Case; 6] = [
        (
            "a local command's step parameter",
            "",
            vec![
                wrap,
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - wrap:\n      inner: [node/install]\n",
                ),
            ],
        ),
        (
            "a listed orb's step parameter",
            "  orbs_without_pipeline_values: [node]\n",
            vec![(
                JOB,
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install-packages:\n      x: [aws/setup]\n",
            )],
        ),
        (
            "a local command's own steps",
            "",
            vec![
                install,
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - install\n",
                ),
            ],
        ),
        (
            "a when step",
            "",
            vec![(
                JOB,
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - when:\n      condition: true\n      steps: [node/install]\n",
            )],
        ),
        (
            "an orb step with parameters, as a mapping key",
            "",
            vec![(
                JOB,
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install: { node-version: \"20\" }\n",
            )],
        ),
        (
            "the job's executor",
            "",
            vec![(
                JOB,
                "inputs: [\"src/**/*\"]\ncircleci:\n  executor: node/default\nsteps:\n  - run: echo hi\n",
            )],
        ),
    ];
    for (case, circleci, files) in cases {
        let job = generated_job(circleci, &files);
        assert!(!job.contains("cigen hash"), "{case}: {job}");
    }
    // Listed and pinned, the same executor is planned.
    let job = generated_job(
        "  orbs_without_pipeline_values: [node]\n",
        &[(
            JOB,
            "inputs: [\"src/**/*\"]\ncircleci:\n  executor: node/default\nsteps:\n  - run: echo hi\n",
        )],
    );
    assert!(job.contains("cigen hash"), "{job}");
}

/// A pipeline value in the checkout's options, or in a mapping's key, goes into the hash.
#[test]
fn values_in_checkout_options_and_in_keys_are_hashed() {
    let parameters = "  parameters:\n    depth:\n      type: string\n      default: \"1\"\n";
    let job = generated_job(
        &format!(
            "{parameters}  checkout:\n    fetch_options: --depth << pipeline.parameters.depth >>\n"
        ),
        &[(
            JOB,
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo hi\n",
        )],
    );
    assert!(
        job.contains("--uses-pipeline-value 'job=pipeline.parameters.depth'"),
        "checkout: {job}"
    );
    let job = generated_job(
        parameters,
        &[(
            JOB,
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run:\n      command: echo hi\n      environment:\n        \"V_<< pipeline.parameters.depth >>\": x\n",
        )],
    );
    assert!(
        job.contains("--uses-pipeline-value 'job=pipeline.parameters.depth'"),
        "key: {job}"
    );
}

/// A pipeline value that picks the step or executor to use: which one runs, and so what it
/// reads, is decided per pipeline, so the job always runs, orbs or not. A value used elsewhere
/// is still hashed.
#[test]
fn a_pipeline_value_that_picks_a_step_or_executor_keeps_the_job_running() {
    let parameters = "  parameters:\n    e:\n      type: string\n      default: node/default\n";
    let wrap = (
        ".cigen/commands/wrap.yml",
        "description: Wraps steps\nparameters:\n  inner:\n    type: steps\nsteps:\n  - steps: << parameters.inner >>\n",
    );
    let cases: [Case; 9] = [
        (
            "an executor parameter's default",
            parameters,
            vec![
                (
                    ".cigen/commands/pick.yml",
                    "description: Picks\nparameters:\n  e:\n    type: executor\n    default: \"<< pipeline.parameters.e >>\"\nsteps:\n  - run: echo hi\n",
                ),
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - pick\n",
                ),
            ],
        ),
        (
            "a steps parameter's default",
            parameters,
            vec![
                (
                    ".cigen/commands/pick.yml",
                    "description: Picks\nparameters:\n  inner:\n    type: steps\n    default: [\"<< pipeline.parameters.e >>\"]\nsteps:\n  - steps: << parameters.inner >>\n",
                ),
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - pick\n",
                ),
            ],
        ),
        (
            "a step parameter holding steps",
            parameters,
            vec![
                wrap,
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - wrap:\n      inner: [\"<< pipeline.parameters.e >>\"]\n",
                ),
            ],
        ),
        (
            "a command's string parameter, which it may use as a step name",
            parameters,
            vec![
                (
                    ".cigen/commands/pick.yml",
                    "description: Picks\nparameters:\n  name:\n    type: string\nsteps:\n  - run: echo << parameters.name >>\n",
                ),
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - pick: { name: \"<< pipeline.parameters.e >>\" }\n",
                ),
            ],
        ),
        (
            "a config command's step",
            parameters,
            vec![
                (
                    ".cigen/commands/choose.yml",
                    "description: Picks\nsteps:\n  - \"<< pipeline.parameters.e >>\"\n",
                ),
                (
                    JOB,
                    "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - choose\n",
                ),
            ],
        ),
        (
            "an executor",
            parameters,
            vec![(
                JOB,
                "inputs: [\"src/**/*\"]\ncircleci:\n  executor: \"<< pipeline.parameters.e >>\"\nsteps:\n  - run: echo hi\n",
            )],
        ),
        (
            "an executor's name",
            parameters,
            vec![(
                JOB,
                "inputs: [\"src/**/*\"]\ncircleci:\n  executor:\n    name: \"<< pipeline.parameters.e >>\"\nsteps:\n  - run: echo hi\n",
            )],
        ),
        (
            "a bare step",
            parameters,
            vec![(
                JOB,
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - \"<< pipeline.parameters.e >>\"\n",
            )],
        ),
        (
            "a step with parameters, inside a when",
            parameters,
            vec![(
                JOB,
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - when:\n      condition: true\n      steps:\n        - \"<< pipeline.parameters.e >>\": { x: 1 }\n",
            )],
        ),
    ];
    for (case, circleci, files) in cases {
        let job = generated_job(circleci, &files);
        assert!(!job.contains("cigen hash"), "{case}: {job}");
    }
    let job = generated_job(
        parameters,
        &[(
            JOB,
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo << pipeline.parameters.e >>\n",
        )],
    );
    assert!(
        job.contains("--uses-pipeline-value 'job=pipeline.parameters.e'"),
        "{job}"
    );
}

/// A string parameter's default holding a pipeline value is hashed as usual: only `executor` and
/// `steps` parameters name what runs.
#[test]
fn a_string_parameters_default_is_hashed() {
    let job = generated_job(
        "  parameters:\n    e:\n      type: string\n      default: x\n",
        &[
            (
                ".cigen/commands/say.yml",
                "description: Says\nparameters:\n  what:\n    type: string\n    default: \"<< pipeline.parameters.e >>\"\nsteps:\n  - run: echo << parameters.what >>\n",
            ),
            (
                JOB,
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - say\n",
            ),
        ],
    );
    assert!(
        job.contains("--uses-pipeline-value 'job=pipeline.parameters.e'"),
        "{job}"
    );
}
