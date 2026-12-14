//! The plan hands a job the Rust manifests it resolved (`rust_channels_<job>`, read by the job's
//! hash step as `CIGEN_RUST_CHANNELS`) only where hashing the job can float a Rust channel: a
//! job with the rust module, or one that needs such a job. A job whose modules float none (the
//! java module's) gets neither the output nor the variable, which would always be empty.

mod support;

use support::fixture_repo::FixtureRepo;
use support::java::{ROOT_POM, module_pom};
use support::rust_planned::{PLANNER, project};
use support::skip::WORKFLOW;

fn workflow(repo: &FixtureRepo) -> String {
    std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()
}

#[test]
fn a_java_job_gets_no_rust_channels() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{PLANNER}    jobs:\n      test:\n        \
             image: ubuntu-latest\n        modules: [java]\n        inputs: ['lib/src/**']\n        \
             steps:\n          - run: mvn verify\n"
        ),
    )
    .write(".java-version", "21\n")
    .write("pom.xml", ROOT_POM)
    .write("lib/pom.xml", &module_pom("lib"))
    .write("app/pom.xml", &module_pom("app"))
    .write("lib/src/Greeting.txt", "hello\n")
    .generate();
    let workflow = workflow(&repo);
    let output = |prefix| support::planner_steps::plan_output(&workflow, prefix, "test");
    assert!(workflow.contains(&output("node_releases")), "{workflow}");
    assert!(!workflow.contains(&output("rust_channels")), "{workflow}");
    assert!(!workflow.contains("CIGEN_RUST_CHANNELS"), "{workflow}");
}

#[test]
fn a_rust_job_gets_its_rust_channels() {
    let repo = project("github", PLANNER, "");
    let workflow = workflow(&repo);
    let channels = support::planner_steps::plan_output(&workflow, "rust_channels", "test");
    assert!(workflow.contains(&channels), "{workflow}");
    assert!(
        workflow.contains(&format!(
            "CIGEN_RUST_CHANNELS: ${{{{ needs.cigen_plan.outputs.{channels} }}}}"
        )),
        "{workflow}"
    );
}
