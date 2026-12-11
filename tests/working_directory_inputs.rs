//! A script a step runs from its working directory is an input of the job, wherever the
//! directory is set: the step's `working-directory`, GitHub's `defaults.run.working-directory`
//! (job, workflow or top level), a `cd` earlier in the script, or a CircleCI run step's
//! `working_directory`. Missing one is a false skip: editing the script left the job skipping.

mod support;

use support::skip::{WORKFLOW, push, simulator};
use support::working_directory::{
    SCRIPT, editing_reruns, editing_the_script_reruns, fixture, fixture_in, job_hash,
};

#[test]
fn a_steps_working_directory() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - name: Run tests\n            run: sh ./check.sh\n            \
         working-directory: tools\n",
    ));
}

#[test]
fn a_working_directory_below_the_script_with_dot_dot() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - name: Run tests\n            run: sh ../check.sh\n            \
         working-directory: tools/sub\n",
    ));
}

#[test]
fn a_cd_earlier_in_the_script() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - run: { name: Run tests, command: cd tools && sh check.sh }\n",
    ));
}

#[test]
fn the_jobs_default_working_directory() {
    editing_the_script_reruns(&fixture(
        "",
        "        github:\n          defaults:\n            run:\n              \
         working-directory: tools\n",
        "          - run: { name: Run tests, command: sh check.sh }\n",
    ));
}

#[test]
fn the_top_level_default_working_directory() {
    editing_the_script_reruns(&fixture(
        "github:\n  defaults:\n    run:\n      working-directory: tools\n",
        "",
        "          - run: { name: Run tests, command: sh check.sh }\n",
    ));
}

/// A `cd` from where an earlier `cd` went: `cd a && cd b` reaches `a/b`.
#[test]
fn a_cd_after_a_cd() {
    let step = "          - run: { name: Run tests, command: cd tools && cd sub && sh x.sh }\n";
    editing_reruns(
        &fixture_in("", "", "", step, "tools/sub/x.sh"),
        "tools/sub/x.sh",
    );
}

#[test]
fn a_cd_after_a_cd_on_separate_lines() {
    let step = "          - run:\n              name: Run tests\n              command: |\n                \
                cd tools\n                cd sub\n                sh x.sh\n";
    editing_reruns(
        &fixture_in("", "", "", step, "tools/sub/x.sh"),
        "tools/sub/x.sh",
    );
}

#[test]
fn a_cd_back_up_after_a_cd() {
    let step =
        "          - run: { name: Run tests, command: cd tools/sub && cd .. && sh check.sh }\n";
    editing_the_script_reruns(&fixture("", "", step));
}

#[test]
fn a_cd_with_a_flag() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - run: { name: Run tests, command: cd -P tools && sh check.sh }\n",
    ));
}

/// The workspace written as an expression or a variable is the project root.
#[test]
fn the_workspace_as_an_expression_or_a_variable() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - name: Run tests\n            run: sh ./check.sh\n            \
         working-directory: ${{ github.workspace }}/tools\n",
    ));
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - run:\n              name: Run tests\n              command: cd \"$GITHUB_WORKSPACE/tools\" && sh check.sh\n",
    ));
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - run:\n              name: Run tests\n              command: sh \"${GITHUB_WORKSPACE}/tools/check.sh\"\n",
    ));
}

#[test]
fn the_workflows_default_working_directory() {
    editing_the_script_reruns(&fixture_in(
        "",
        "    github:\n      defaults:\n        run:\n          working-directory: tools\n",
        "",
        "          - run: { name: Run tests, command: sh check.sh }\n",
        SCRIPT,
    ));
}

/// A directory cigen can't place could hold any file: under `strict_inputs` the step is an
/// error, and a job that sets `always_run` gets a warning naming it and runs every time.
#[test]
fn a_directory_cigen_cant_place_always_runs() {
    let step = "          - run:\n              name: Run tests\n              command: cd \"$DIR\" && sh check.sh\n";
    let repo = fixture("", "        env:\n          DIR: tools\n", step);
    assert!(!repo.path().join(WORKFLOW).exists());
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains(support::REFUSED) && error.contains("`$DIR`"),
        "{error}"
    );

    let repo = fixture(
        "",
        "        always_run: true\n        env:\n          DIR: tools\n",
        step,
    );
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(!workflow.contains("cigen hash"), "{workflow}");
    let generate = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&generate.stderr);
    assert!(
        stderr.contains("job `test` always runs: its steps use `$DIR`"),
        "{stderr}"
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(run.job("test").ran("Run tests"), "{run}");
    }
}

/// A CircleCI job checks the repository out into its own `working_directory`, so only a run
/// step's `working_directory` moves where its paths start.
#[test]
fn a_circleci_run_steps_working_directory() {
    let config = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                  image: cimg/base:current\n        inputs: ['src/**']\n        \
                  circleci:\n          working_directory: ~/repo\n        steps:\n          \
                  - run:\n              name: Run tests\n              command: sh check.sh\n              \
                  working_directory: tools\n";
    let hash = |script: &str| {
        job_hash(&[
            ("cigen.yml", config),
            ("tools/check.sh", script),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_ne!(hash("echo checking\n"), hash("echo checking harder\n"));
}

/// A file in the working directory that no word names stays out of the hash.
#[test]
fn a_file_no_step_names_still_skips() {
    let hash = |text: &str| {
        job_hash(&[
            (
                "cigen.yml",
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                 image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
                 - name: Run tests\n            run: sh ./check.sh\n            \
                 working-directory: tools\n",
            ),
            ("tools/check.sh", "echo checking\n"),
            ("tools/other.sh", text),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_eq!(hash("echo one\n"), hash("echo two\n"));
}

/// The planner, the gate and a planned job's own steps start in the workspace root under the
/// workflow's default working directory, so planning, recording and skipping still work.
#[test]
fn a_planned_workflow_with_a_default_working_directory() {
    let repo = fixture_in(
        "",
        "    skip: planner\n    github:\n      defaults:\n        run:\n          working-directory: tools\n",
        "",
        "          - run: { name: Run tests, command: sh check.sh }\n",
        SCRIPT,
    );
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    for job in ["cigen_plan", "cigen_gate", "test"] {
        for step in workflow["jobs"][job]["steps"].as_sequence().unwrap() {
            if step.get("run").is_some() && step["name"].as_str() != Some("Run tests") {
                assert_eq!(
                    step["working-directory"].as_str(),
                    Some("${{ github.workspace }}"),
                    "{job}: {step:?}"
                );
            }
        }
    }
    let mut sim = simulator(&repo);
    let ran = |run: &cigen_mockci::RunReport| !run.job("test").steps.is_empty();
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(ran(&run), "{run}");
    assert!(run.job("cigen_gate").ran("Record test"), "{run}");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(!ran(&run), "{run}");
    repo.write(SCRIPT, "echo checking harder\n");
    let changed = repo.commit("change the script");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(ran(&run), "{run}");
}

/// The step that checks a stated `runner_platform` runs before the checkout, so a workflow's
/// default working directory, which doesn't exist yet there, must not move it: like cigen's other
/// steps, it starts in the workspace. The job still skips and reruns on its script.
#[test]
fn a_stated_platforms_check_starts_in_the_workspace() {
    let repo = fixture_in(
        "",
        "    github:\n      defaults:\n        run:\n          working-directory: tools\n",
        "        runner_platform: linux\n        github:\n          \
         runs-on: ${{ fromJSON(vars.RUNNER || '\"ubuntu-latest\"') }}\n",
        "          - run: { name: Run tests, command: sh check.sh }\n",
        SCRIPT,
    );
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let check = steps
        .iter()
        .find(|step| step["name"] == "Check the runner's platform")
        .expect("the platform check step");
    assert_eq!(
        check["working-directory"],
        serde_yaml::Value::from("${{ github.workspace }}"),
        "{check:?}"
    );
    editing_the_script_reruns(&repo);
}
