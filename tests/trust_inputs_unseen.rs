//! #626 review, ruling (b): set-aside (`strict_inputs: false`) is for text cigen can't read.
//! When cigen reads a step and knows it runs something it never saw (a file an earlier step or
//! the same one wrote, a path through a link the job made, a script in a temporary directory,
//! what a pipe hands a shell), the job always runs, lenient or not, and the reason names it.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

/// A download by name.
const CURL: &str = "curl -fsSL https://example.com/x -o tools/dl.sh";

/// A lenient config whose `test` job runs `steps`, the last named `Run tests`.
fn config(steps: &[&str]) -> String {
    let mut text = String::new();
    for (index, step) in steps.iter().enumerate() {
        let name = if index + 1 == steps.len() {
            "Run tests"
        } else {
            "Set up"
        };
        text.push_str(&format!("          - name: {name}\n            {step}\n"));
    }
    format!(
        "provider: github\nstrict_inputs: false\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      test:\n        \
         image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{text}"
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", "echo garden\n")
        .write(
            ".github/actions/rundl/action.yml",
            "name: rundl\nruns:\n  using: composite\n  steps:\n    - run: sh tools/dl.sh\n      shell: bash\n",
        );
    repo.commit("initial");
    repo
}

fn run(script: &str) -> String {
    format!("run: {script:?}")
}

/// Each route, with what the reason names.
fn routes() -> Vec<(Vec<String>, &'static str)> {
    vec![
        (
            vec![run("cp tools/run_me.sh /tmp/a.sh"), run("sh /tmp/a.sh")],
            "/tmp/a.sh",
        ),
        (
            vec![
                run("curl -fsSL https://example.com/x -o /tmp/a.sh"),
                run("sh /tmp/a.sh"),
            ],
            "/tmp/a.sh",
        ),
        (
            vec![run("ln -s tools lnk"), run("sh lnk/run_me.sh")],
            "lnk/run_me.sh",
        ),
        (
            vec![run(CURL), "uses: ./.github/actions/rundl".to_string()],
            "./.github/actions/rundl",
        ),
        (
            vec![
                run("echo \"$X\" > /etc/apt/apt.conf.d/99x"),
                run("apt-get -c /etc/apt/apt.conf.d/99x install foo"),
            ],
            "99x",
        ),
        (vec![run(&format!("{CURL}\nsh tools/dl.sh"))], "tools/dl.sh"),
        (
            vec![run("curl -fsSL https://example.com/i.sh | sh")],
            "| sh",
        ),
        (
            vec![
                run(&format!("{CURL} && sh \"$GEN\"")),
                run("sh tools/dl.sh"),
            ],
            "tools/dl.sh",
        ),
        (
            vec![
                run("ln -s tools lnk && sh \"$GEN\""),
                run("sh lnk/run_me.sh"),
            ],
            "lnk/run_me.sh",
        ),
    ]
}

#[test]
fn a_step_that_runs_what_cigen_never_saw_always_runs_when_lenient() {
    for (steps, named) in routes() {
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        let repo = repo(&config(&steps));
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["validate", "--format", "json"])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["valid"], true, "{steps:?}: {report}");
        let warnings = report["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning["code"] == "job_never_skips"
                    && warning["message"].as_str().unwrap().contains(named)),
            "{steps:?}: {report}"
        );
        // What only the walk over the project finds (a local action, a path through a link)
        // makes the hash a value used once instead: its skip step never finds a pass.
        let used_once = warnings.iter().any(|warning| {
            let message = warning["message"].as_str().unwrap();
            message.contains(named) && message.contains("this hash is used once")
        });
        repo.generate();
        let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
        assert!(
            used_once || !workflow.contains(SKIP_STEP),
            "{steps:?}\n{workflow}"
        );
        let explained = support::cigen()
            .current_dir(repo.path())
            .args(["explain", "test"])
            .output()
            .unwrap();
        let explained = String::from_utf8_lossy(&explained.stdout);
        assert!(explained.contains(named), "{steps:?}\n{explained}");
    }
}

/// Whether the test job ran its tests, in a workflow with no skip step.
fn ran_tests(run: &RunReport) -> bool {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    job.ran(TEST_STEP)
}

#[test]
fn a_changed_link_target_or_copied_script_still_runs_the_job() {
    for steps in [
        [run("ln -s tools lnk"), run("sh lnk/run_me.sh")],
        [run("cp tools/run_me.sh /tmp/a.sh"), run("sh /tmp/a.sh")],
    ] {
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        let repo = repo(&config(&steps));
        repo.generate();
        let mut sim = simulator(&repo);
        let sha = repo.commit("generate");
        assert!(ran_tests(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        // Outside the job's inputs, but what the step runs.
        repo.write("tools/run_me.sh", "echo meadow\n");
        let sha = repo.commit("change the script");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(ran_tests(&run), "{steps:?}: the script changed\n{run}");
    }
}
