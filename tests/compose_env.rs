//! What a compose command reads from its environment (#650's review): `COMPOSE_FILE` and
//! `COMPOSE_ENV_FILES` from each source a provider merges into the job (a GitHub `env:`, a
//! CircleCI job's `environment`, its first docker image's and its executor's), and the `.env` and
//! `--env-file` files. A literal value is read; one cigen can't see makes the job always run.

mod support;

use support::compose_routes::{
    MOUNTS_CI, Outcome, changed, outcome_for, outcome_with, service, steps, unhashable,
};

#[test]
fn compose_file_from_env_is_read_or_refused() {
    let plain = service("");
    let mounting = service(MOUNTS_CI);
    let files = [
        ("compose.yaml", plain.as_str()),
        ("b.yml", mounting.as_str()),
    ];
    // A literal value in the job's or the step's `env:` names the file.
    let job_env = format!(
        "        env:\n          COMPOSE_FILE: b.yml\n{}",
        steps(&["docker compose up"])
    );
    changed(&job_env, &files, "ci/test.sh");
    let step_env = "        steps:\n          - run: docker compose up\n            env:\n              COMPOSE_FILE: b.yml\n";
    changed(step_env, &files, "ci/test.sh");
    // Anywhere else, cigen can't know it.
    let mut with_env = files.to_vec();
    with_env.push((".env", "COMPOSE_FILE=b.yml\n"));
    unhashable(&steps(&["docker compose up"]), &with_env);
    let mut with_env_file = files.to_vec();
    with_env_file.push(("ci/ci.env", "COMPOSE_FILE=b.yml\n"));
    unhashable(
        &steps(&["docker compose --env-file ci/ci.env up"]),
        &with_env_file,
    );
    let written = steps(&[
        "echo COMPOSE_FILE=b.yml >> \"$GITHUB_ENV\"",
        "docker compose up",
    ]);
    unhashable(&written, &files);
    // An `unset` sourced before later steps (#801) takes the job's value away: compose then
    // reads `compose.yaml`, so cigen can't take `b.yml` from the job's `env:`.
    let unset = format!(
        "        env:\n          COMPOSE_FILE: b.yml\n{}",
        steps(&[
            "echo 'unset COMPOSE_FILE' >> \"$BASH_ENV\"",
            "docker compose up"
        ])
    );
    unhashable(&unset, &files);
}

#[test]
fn env_files_are_inputs() {
    let compose = service("    environment:\n      X: ${X}\n");
    let files = [
        ("compose.yaml", compose.as_str()),
        (".env", "X=1\n"),
        ("ci/ci.env", "X=2\n"),
    ];
    changed(&steps(&["docker compose up"]), &files, ".env");
    changed(
        &steps(&["docker compose --env-file ci/ci.env up"]),
        &files,
        "ci/ci.env",
    );
}

#[test]
fn compose_env_files_from_env_are_inputs() {
    let compose = service("    environment:\n      X: ${X}\n");
    let files = [
        ("compose.yaml", compose.as_str()),
        ("ci/a.env", "X=1\n"),
        ("ci/b.env", "X=2\n"),
    ];
    let job_env = format!(
        "        env:\n          COMPOSE_ENV_FILES: ci/a.env,ci/b.env\n{}",
        steps(&["docker compose up"])
    );
    for edited in ["ci/a.env", "ci/b.env"] {
        changed(&job_env, &files, edited);
    }
    let unseen = steps(&[
        "echo COMPOSE_ENV_FILES=ci/a.env >> \"$GITHUB_ENV\"",
        "docker compose up",
    ]);
    unhashable(&unseen, &files);
}

#[test]
fn a_circleci_jobs_environment_is_read() {
    let plain = service("");
    let mounting = service(MOUNTS_CI);
    let files = [
        ("compose.yaml", plain.as_str()),
        ("b.yml", mounting.as_str()),
    ];
    let body = format!(
        "        circleci:\n          environment:\n            COMPOSE_FILE: b.yml\n{}",
        steps(&["docker compose up"])
    );
    assert_eq!(
        outcome_for("circleci", &body, &files, "ci/test.sh"),
        Outcome::Changed
    );
    let variable = format!(
        "        circleci:\n          environment:\n            COMPOSE_FILE: $F\n{}",
        steps(&["docker compose up"])
    );
    assert_eq!(
        outcome_for("circleci", &variable, &files, "ci/test.sh"),
        Outcome::Unhashable
    );
    // The checks of what any `env:` sets read the same environment.
    let shell = format!(
        "        circleci:\n          environment:\n            BASH_ENV: ci/test.sh\n{}",
        steps(&["echo hi"])
    );
    assert_eq!(
        outcome_for("circleci", &shell, &files, "ci/test.sh"),
        Outcome::Unhashable
    );
}

#[test]
fn a_circleci_image_and_executor_environment_is_read() {
    let plain = service("");
    let mounting = service(MOUNTS_CI);
    let files = [
        ("compose.yaml", plain.as_str()),
        ("b.yml", mounting.as_str()),
    ];
    let up = steps(&["docker compose up"]);
    // The first docker image's `environment`.
    let image = format!(
        "        circleci:\n          docker:\n            - image: cimg/base:current\n              \
         environment:\n                COMPOSE_FILE: b.yml\n{up}"
    );
    assert_eq!(
        outcome_for("circleci", &image, &files, "ci/test.sh"),
        Outcome::Changed
    );
    // An executor the config defines, with its `environment`.
    let top = "circleci:\n  executors:\n    box:\n      docker:\n        - image: cimg/base:current\n      \
               environment:\n        COMPOSE_FILE: b.yml\n";
    let named = format!("        circleci:\n          executor: box\n{up}");
    assert_eq!(
        outcome_with("circleci", top, &named, &files, "ci/test.sh"),
        Outcome::Changed
    );
    // An executor cigen can't see (an orb's) may set it: the job always runs.
    let orb = format!("        circleci:\n          executor: tools/default\n{up}");
    assert_eq!(
        outcome_for("circleci", &orb, &files, "ci/test.sh"),
        Outcome::Unhashable
    );
    // A parameter in a value is no literal.
    let parameter = format!(
        "        circleci:\n          environment:\n            COMPOSE_FILE: << pipeline.parameters.f >>\n{up}"
    );
    assert_eq!(
        outcome_for("circleci", &parameter, &files, "ci/test.sh"),
        Outcome::Unhashable
    );
}

/// `COMPOSE_ENV_FILES` from a command's parameter (`<< parameters.files >>`) in the step's env is no
/// literal, whether the job passes a value or takes the default: cigen can't tell which files
/// compose reads, so the job always runs, on either provider, and never skips on an edit. (GitHub
/// fills the value in when it inlines the command, so it could be read there; it isn't yet.)
#[test]
fn compose_env_files_from_a_command_parameter() {
    let compose = service("    environment:\n      X: ${X}\n");
    let files = [
        ("compose.yaml", compose.as_str()),
        ("ci/a.env", "X=1\n"),
        ("ci/b.env", "X=2\n"),
    ];
    let top = "commands:\n  up:\n    description: Starts the services\n    parameters:\n      files:\n        \
               type: string\n        default: ci/a.env\n    steps:\n      - run:\n          command: docker compose up\n          \
               environment:\n            COMPOSE_ENV_FILES: << parameters.files >>\n";
    let given = "        steps:\n          - up: { files: ci/b.env }\n";
    let default = "        steps:\n          - up\n";
    for provider in ["github", "circleci"] {
        for (body, edited) in [(given, "ci/b.env"), (default, "ci/a.env")] {
            let outcome =
                support::compose_routes::outcome_with(provider, top, body, &files, edited);
            assert_eq!(outcome, Outcome::Unhashable, "{provider} {edited}\n{body}");
        }
    }
}
