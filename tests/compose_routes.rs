//! Every way a compose file gives its services project files (#632, #650's review): merge keys,
//! `run`'s own mounts, `COMPOSE_FILE` from `env:`, `.env` and `--env-file`, a local bind volume,
//! compose inside `sh -c` and `$( )`, `nerdctl compose`, a Windows drive, a project in a
//! subfolder, `watch` and builds. Each edit of a file a service gets must change the job's hash or
//! leave it unhashable, never leave it the same.

mod support;

use support::container_mounts::{Outcome, hash, write};

/// What editing `edited` does to the hash of job `test`, whose lines below `test:` (indented
/// eight spaces) are `body`, among `files`.
fn outcome(body: &str, files: &[(&str, &str)], edited: &str) -> Outcome {
    outcome_for("github", body, files, edited)
}

/// [`outcome`] for `provider` (GitHub with its planner, or CircleCI).
fn outcome_for(provider: &str, body: &str, files: &[(&str, &str)], edited: &str) -> Outcome {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let status = cigen::git::command(root).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    let skip = if provider == "github" {
        "    skip: planner\n"
    } else {
        ""
    };
    let config = format!(
        "provider: {provider}\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n{body}"
    );
    write(root, "cigen.yml", &config);
    write(root, "src/lib.rs", "pub fn f() {}\n");
    write(root, "ci/test.sh", "echo one\n");
    for (path, text) in files {
        write(root, path, text);
    }
    git(&["add", "-A"]);
    let before = hash(root);
    if before != hash(root) {
        return Outcome::Unhashable;
    }
    write(root, edited, "# edited\n");
    if before == hash(root) {
        Outcome::Same
    } else {
        Outcome::Changed
    }
}

/// `steps:` running each command, one step each.
fn steps(commands: &[&str]) -> String {
    let mut text = "        steps:\n".to_string();
    for command in commands {
        text.push_str(&format!(
            "          - run: '{}'\n",
            command.replace('\'', "''")
        ));
    }
    text
}

/// A compose file with service `t` and `rest` below its image.
fn service(rest: &str) -> String {
    format!("services:\n  t:\n    image: alpine\n{rest}")
}

const MOUNTS_CI: &str = "    volumes: [./ci:/w]\n";

fn changed(body: &str, files: &[(&str, &str)], edited: &str) {
    assert_eq!(
        outcome(body, files, edited),
        Outcome::Changed,
        "{body}\n{files:?}"
    );
}

fn unhashable(body: &str, files: &[(&str, &str)]) {
    assert_eq!(
        outcome(body, files, "ci/test.sh"),
        Outcome::Unhashable,
        "{body}\n{files:?}"
    );
}

#[test]
fn merge_keys_are_applied() {
    let base = "x-c: &c\n  image: alpine\n  volumes: [./ci:/w]\nx-d: &d\n  init: true\n";
    for merged in ["<<: *c", "<<: [*c, *d]"] {
        let compose = format!("{base}services:\n  t:\n    {merged}\n");
        let files = [("compose.yaml", compose.as_str())];
        changed(&steps(&["docker compose up"]), &files, "ci/test.sh");
    }
}

#[test]
fn runs_own_mounts_are_read() {
    let compose = service("");
    let files = [("compose.yaml", compose.as_str())];
    for command in [
        "docker compose run --rm -v ./ci:/w t sh /w/test.sh",
        "docker compose run --volume=./ci:/w t",
    ] {
        changed(&steps(&[command]), &files, "ci/test.sh");
    }
}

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
fn a_local_bind_volume_is_a_mount() {
    let rbind = service("    volumes: [src:/w]\n")
        + "volumes:\n  src:\n    driver_opts: { type: none, o: 'ro,rbind', device: ./ci }\n";
    changed(
        &steps(&["docker compose up"]),
        &[("compose.yaml", rbind.as_str())],
        "ci/test.sh",
    );
    let compose = service("    volumes: [src:/w]\n")
        + "volumes:\n  src:\n    driver: local\n    driver_opts: { type: none, o: bind, device: ./ci }\n";
    changed(
        &steps(&["docker compose up"]),
        &[("compose.yaml", compose.as_str())],
        "ci/test.sh",
    );
    let variable = service("    volumes: [src:/w]\n")
        + "volumes:\n  src:\n    driver_opts: { type: none, o: bind, device: '${PWD}/ci' }\n";
    unhashable(
        &steps(&["docker compose up"]),
        &[("compose.yaml", variable.as_str())],
    );
}

#[test]
fn compose_inside_a_substitution_or_a_shells_command_is_read() {
    let compose = service(MOUNTS_CI);
    let files = [("compose.yaml", compose.as_str())];
    for command in [
        "X=$(docker compose run --rm t)",
        r#"sh -c "docker compose up""#,
        "bash -c 'docker compose up'",
    ] {
        changed(&steps(&[command]), &files, "ci/test.sh");
    }
}

#[test]
fn nerdctl_compose_watch_and_builds_are_read() {
    let compose = service(MOUNTS_CI);
    let files = [("compose.yaml", compose.as_str())];
    for command in ["nerdctl compose up", "docker compose watch"] {
        changed(&steps(&[command]), &files, "ci/test.sh");
    }
    // A build's context and Dockerfile, which the compose file names.
    let built = "services:\n  t:\n    build:\n      context: ci\n      dockerfile: Dockerfile\n";
    let files = [("compose.yaml", built), ("ci/Dockerfile", "FROM alpine\n")];
    for command in ["docker compose up --build", "docker compose build"] {
        changed(&steps(&[command]), &files, "ci/test.sh");
        changed(&steps(&[command]), &files, "ci/Dockerfile");
    }
}

#[test]
fn a_windows_drive_is_never_left_out() {
    let compose = service("    volumes:\n      - 'D:\\a\\r\\r:/w'\n");
    unhashable(
        &steps(&["docker compose up"]),
        &[("compose.yaml", compose.as_str())],
    );
}

#[test]
fn a_project_in_a_subfolder_is_read() {
    let compose = service(MOUNTS_CI);
    let files = [
        ("app/compose.yaml", compose.as_str()),
        ("app/ci/test.sh", "echo a\n"),
    ];
    changed(
        &steps(&["cd app && docker compose up"]),
        &files,
        "app/ci/test.sh",
    );
    let working =
        "        steps:\n          - run: docker compose up\n            working-directory: app\n";
    changed(working, &files, "app/ci/test.sh");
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
fn an_unknown_global_option_before_compose_always_runs() {
    let compose = service(MOUNTS_CI);
    let files = [("compose.yaml", compose.as_str())];
    for command in [
        "docker --weird x compose up",
        "nerdctl --weird x compose up",
    ] {
        unhashable(&steps(&[command]), &files);
    }
    // A short option's value after `=` is read.
    changed(
        &steps(&["docker -H=unix:///d.sock compose -p=ci up"]),
        &files,
        "ci/test.sh",
    );
}
