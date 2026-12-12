//! `cigen validate` warns when a job with service containers uses a step that restarts Docker,
//! which stops them (#704): the runner-speedup action `lockyer-labs/github-actions-hacks` with
//! its `docker` input left on, or its `/docker` sub-action.

mod support;

use support::fixture_repo::FixtureRepo;

const SHA: &str = "f84aa28deec7c0c75ebd8261cb7683f70680b9b6";
const CODE: &str = "restarts Docker, which stops them";

/// `validate`'s output for a project whose job `test` has `services` (YAML lines under the job)
/// and the step `step`, with `commands` (YAML under `commands:`) beside it.
fn validate(services: &str, step: &str, commands: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nservices:\n  db:\n    image: postgres:17\n    env: {{ POSTGRES_PASSWORD: postgres }}\n\
             commands:\n  noop:\n    steps:\n      - run: 'true'\n{commands}\
             workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{services}\
             \x20       inputs: ['src/**']\n        steps:\n          {step}\n          - run: cargo test\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("project");
    let output = (support::cigen().current_dir(repo.path()))
        .args(["validate"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

const PLAIN: &str = "        services: [db]\n";
const MODULE: &str = "        modules:\n          - services: { postgres: '17' }\n";
/// Services passed to GitHub as they are, in the job's `github:` block.
const PASSED_ON: &str =
    "        github:\n          services:\n            pg:\n              image: postgres:17\n";

#[test]
fn a_step_that_restarts_docker_beside_services_is_warned() {
    let all_in_one = format!("- uses: lockyer-labs/github-actions-hacks@{SHA}");
    let docker_only = format!("- uses: lockyer-labs/github-actions-hacks/docker@{SHA}");
    let in_command =
        format!("  hacks:\n    steps:\n      - uses: lockyer-labs/github-actions-hacks@{SHA}\n");
    for (services, step, commands) in [
        (PLAIN, all_in_one.as_str(), ""),
        (MODULE, all_in_one.as_str(), ""),
        (PLAIN, docker_only.as_str(), ""),
        (PASSED_ON, all_in_one.as_str(), ""),
        (PLAIN, "- hacks", in_command.as_str()),
    ] {
        let out = validate(services, step, commands);
        assert!(out.contains(CODE), "{services}{step}: {out}");
        assert!(out.contains("docker: false"), "{out}");
        // A step from a command is named with its command.
        assert_eq!(
            out.contains("in its command `hacks`"),
            step == "- hacks",
            "{out}"
        );
    }
}

#[test]
fn no_warning_without_services_or_with_docker_off() {
    let all_in_one = format!("- uses: lockyer-labs/github-actions-hacks@{SHA}");
    let off = format!(
        "- uses: lockyer-labs/github-actions-hacks@{SHA}\n            with: {{ docker: false }}"
    );
    let apt = format!("- uses: lockyer-labs/github-actions-hacks/apt@{SHA}");
    // GitHub's `==` ignores case: `inputs.docker == 'true'` is false for `'False'`.
    let off_capital = format!(
        "- uses: lockyer-labs/github-actions-hacks@{SHA}\n            with: {{ docker: 'False' }}"
    );
    for (services, step) in [
        (PASSED_ON, off.as_str()),
        (PLAIN, off_capital.as_str()),
        ("", all_in_one.as_str()),
        (PLAIN, off.as_str()),
        (MODULE, off.as_str()),
        (PLAIN, apt.as_str()),
        (PLAIN, "- noop"),
    ] {
        let out = validate(services, step, "");
        assert!(!out.contains(CODE), "{services}{step}: {out}");
        assert!(out.contains("valid"), "{services}{step}: {out}");
    }
}
