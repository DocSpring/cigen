//! Project files a compose command's services are given (#632). Each case edits a file a service
//! runs or reads, or the compose file itself, and asserts the job's hash changes, so the job runs;
//! the controls (a named volume, a file no service names) leave it as it was, and a compose file
//! cigen can't follow makes the job always run.

mod support;

use std::path::Path;

/// A repository whose job `test` declares `src/**`, runs `command`, and has `files`.
fn repo(command: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let status = cigen::git::command(root).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    let quoted = command.replace('\'', "''");
    write(
        root,
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: '{quoted}'\n"
        ),
    );
    write(root, "src/lib.rs", "pub fn f() {}\n");
    for (path, text) in files {
        write(root, path, text);
    }
    git(&["add", "-A"]);
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn hash(root: &Path) -> String {
    let output = support::cigen()
        .current_dir(root)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Changed,
    Same,
    Unhashable,
}

/// What editing `edited` does to the hash of a job that runs `command` among `files`.
fn outcome(command: &str, files: &[(&str, &str)], edited: &str) -> Outcome {
    let dir = repo(command, files);
    let before = hash(dir.path());
    if before != hash(dir.path()) {
        return Outcome::Unhashable;
    }
    write(dir.path(), edited, "# edited\n");
    if before == hash(dir.path()) {
        Outcome::Same
    } else {
        Outcome::Changed
    }
}

const COMPOSE: &str = "services:\n  db:\n    image: postgres\n    volumes:\n      - ./db/init.sql:/docker-entrypoint-initdb.d/init.sql\n      \
     - data:/var/lib/postgresql/data\n  app:\n    image: alpine\n    command: sh /app/ci/test.sh\n    volumes:\n      \
     - type: bind\n        source: .\n        target: /app\n    env_file: ci/app.env\nvolumes:\n  data: {}\n";

fn project(compose: &str) -> Vec<(&str, &str)> {
    vec![
        ("compose.yaml", compose),
        ("db/init.sql", "create table t (x int);\n"),
        ("ci/test.sh", "echo one\n"),
        ("ci/app.env", "A=1\n"),
        ("other/notes.txt", "notes\n"),
    ]
}

#[test]
fn editing_a_file_a_service_is_given_makes_the_job_run() {
    // `app` mounts the whole project, so every file counts; `db` mounts one file.
    let files = project(COMPOSE);
    for edited in ["db/init.sql", "ci/test.sh", "ci/app.env", "compose.yaml"] {
        for command in [
            "docker compose up -d",
            "docker compose run --rm app",
            "docker-compose up -d db",
        ] {
            assert_eq!(
                outcome(command, &files, edited),
                Outcome::Changed,
                "{command}: {edited}"
            );
        }
    }
}

#[test]
fn only_what_the_services_are_given_counts() {
    let compose = "services:\n  db:\n    image: postgres\n    volumes:\n      - ./db/init.sql:/init.sql\n      - data:/data\n";
    let files = project(compose);
    assert_eq!(
        outcome("docker compose up -d", &files, "db/init.sql"),
        Outcome::Changed
    );
    // No service is given these: the job still skips.
    for edited in ["ci/test.sh", "other/notes.txt"] {
        assert_eq!(
            outcome("docker compose up -d", &files, edited),
            Outcome::Same,
            "{edited}"
        );
    }
    // A command that starts nothing reads no compose file.
    assert_eq!(
        outcome("docker compose down -v", &files, "db/init.sql"),
        Outcome::Same
    );
}

#[test]
fn a_named_compose_file_and_one_above_the_step_are_read() {
    let mut files = project(COMPOSE);
    files.retain(|(path, _)| *path != "compose.yaml");
    files.push((
        "ci/compose.yml",
        "services:\n  db:\n    image: postgres\n    volumes:\n      - ../db/init.sql:/init.sql\n",
    ));
    assert_eq!(
        outcome(
            "docker compose -f ci/compose.yml up -d",
            &files,
            "db/init.sql"
        ),
        Outcome::Changed
    );
    // Run from a folder below the compose file, compose finds it above.
    let files = project(COMPOSE);
    assert_eq!(
        outcome("cd ci && docker compose up -d", &files, "db/init.sql"),
        Outcome::Changed
    );
}

#[test]
fn a_compose_file_cigen_cant_follow_makes_the_job_always_run() {
    for (command, compose) in [
        (
            "docker compose up -d",
            "services:\n  app:\n    image: alpine\n    volumes:\n      - ${SRC}:/src\n",
        ),
        ("docker compose up -d", "include: [other.yml]\n"),
        ("docker compose up -d", "services: [\n"),
        ("docker compose -f \"$FILE\" up", COMPOSE),
        ("docker compose -f missing.yml up", COMPOSE),
    ] {
        let files = project(compose);
        assert_eq!(
            outcome(command, &files, "ci/test.sh"),
            Outcome::Unhashable,
            "{command}: {compose}"
        );
    }
    // No compose file at all.
    let files = vec![("ci/test.sh", "echo one\n")];
    assert_eq!(
        outcome("docker compose up -d", &files, "ci/test.sh"),
        Outcome::Unhashable
    );
}
