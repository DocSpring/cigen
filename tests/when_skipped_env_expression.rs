//! A stand-in whose job's `env:` is one expression (#642's review): that `env:` can't take
//! `CIGEN_SKIPPED_HASH` and `CIGEN_SKIPPED_PASSED_SHA`, so each stand-in step gets them instead,
//! and neither is ever left out.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

#[test]
fn a_job_env_expression_puts_the_variables_on_each_step() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      lint:\n        \
         inputs: ['src/**']\n        github:\n          env: ${{ fromJSON(vars.LINT_ENV) }}\n        \
         when_skipped:\n          steps:\n            - run: echo one\n            - run: echo two\n        \
         steps:\n          - run: sh src/lint.sh\n",
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let stand_in = &workflow["jobs"]["cigen_skipped_lint"];
    assert_eq!(
        stand_in["env"].as_str(),
        Some("${{ fromJSON(vars.LINT_ENV) }}"),
        "the job's own env is left as it is\n{text}"
    );
    let steps = stand_in["steps"].as_sequence().unwrap();
    let runs: Vec<&Value> = (steps.iter())
        .filter(|step| {
            step.get("run")
                .is_some_and(|run| run.as_str().is_some_and(|run| run.starts_with("echo")))
        })
        .collect();
    assert_eq!(runs.len(), 2, "{text}");
    let output = |prefix| {
        let output = support::planner_steps::plan_output(&text, prefix, "lint");
        format!("${{{{ needs.cigen_plan.outputs.{output} }}}}")
    };
    for step in runs {
        let env = &step["env"];
        assert_eq!(
            env["CIGEN_SKIPPED_HASH"].as_str(),
            Some(output("hash").as_str()),
            "{text}"
        );
        assert_eq!(
            env["CIGEN_SKIPPED_PASSED_SHA"].as_str(),
            Some(output("passed_sha").as_str()),
            "{text}"
        );
    }
}
