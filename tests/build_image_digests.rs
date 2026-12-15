//! The images a step's Docker build or compose services pull (#808): `FROM example/ci:latest`
//! builds on whatever the tag points to when the job runs, and so does a compose service's
//! `image:`, so the job's hash covers the digest the registry gives for each. Each case swaps
//! the digest behind a tag (a `CIGEN_IMAGE_DIGESTS` file stands in for the registry) and asserts
//! what the hash does.

mod support;

use std::path::Path;
use support::container_mounts::{repo_for, write};

/// `cigen hash --job test` with `tag`'s digest set to `digest`; every other reference resolves
/// to one fixed digest.
fn hash_with(root: &Path, tag: &str, digest: char) -> String {
    let file = root.join(".git/digests.json");
    let digests = serde_json::json!({
        tag: format!("sha256:{}", digest.to_string().repeat(64)),
        "*": format!("sha256:{}", "f".repeat(64)),
    });
    std::fs::write(&file, digests.to_string()).unwrap();
    let output = support::cigen()
        .current_dir(root)
        .env("CIGEN_IMAGE_DIGESTS", format!("file://{}", file.display()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
enum Moved {
    /// The hash changes when the tag moves: the job reruns.
    Reruns,
    /// The hash stays: the tag isn't something the job depends on.
    Same,
    /// The hash differs every time: the job always runs.
    Unhashable,
}

/// What the job's hash does when `tag` moves to a new image.
fn when_moves(root: &Path, tag: &str) -> Moved {
    let before = hash_with(root, tag, 'a');
    if before != hash_with(root, tag, 'a') {
        return Moved::Unhashable;
    }
    if before == hash_with(root, tag, 'b') {
        Moved::Same
    } else {
        Moved::Reruns
    }
}

/// A repository whose job runs `command`, with `files` written and staged.
fn repo(command: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = repo_for(command, "github");
    for (path, text) in files {
        write(dir.path(), path, text);
    }
    let status = cigen::git::command(dir.path())
        .args(["add", "-A"])
        .status()
        .unwrap();
    assert!(status.success());
    dir
}

const CI: &str = "example/ci:latest";

#[test]
fn a_from_tag_reruns_the_job_when_the_tag_moves() {
    for (command, dockerfile) in [
        ("docker build app", "app/Dockerfile"),
        (
            "docker build -t app -f docker/ci.Dockerfile .",
            "docker/ci.Dockerfile",
        ),
        ("docker buildx build --load app", "app/Dockerfile"),
    ] {
        let dir = repo(
            command,
            &[(dockerfile, "FROM example/ci:latest\nRUN make\n")],
        );
        assert_eq!(when_moves(dir.path(), CI), Moved::Reruns, "{command}");
    }
    // `docker/build-push-action`'s Dockerfile too.
    let dir = repo("true", &[("app/Dockerfile", "FROM example/ci:latest\n")]);
    write(
        dir.path(),
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - uses: docker/build-push-action@v6\n            \
         with:\n              context: app\n",
    );
    assert_eq!(
        when_moves(dir.path(), CI),
        Moved::Reruns,
        "build-push-action"
    );
}

#[test]
fn a_from_by_digest_keeps_its_hash() {
    let text = format!("FROM example/ci@sha256:{}\n", "c".repeat(64));
    let dir = repo("docker build app", &[("app/Dockerfile", &text)]);
    assert_eq!(when_moves(dir.path(), CI), Moved::Same);
}

/// `FROM build` names the stage above it, which the build makes: no registry is asked. The
/// stage's own image is.
#[test]
fn an_earlier_stage_isnt_looked_up() {
    let text = "FROM example/ci:latest AS build\nRUN make\nFROM build AS test\n\
                COPY --from=build /out /out\n";
    let dir = repo("docker build app", &[("app/Dockerfile", text)]);
    assert_eq!(when_moves(dir.path(), "build"), Moved::Same);
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns);
}

#[test]
fn a_from_arg_reads_its_literal_default_or_the_builds_value() {
    let text = "ARG BASE=example/ci:latest\nFROM ${BASE}\n";
    let dir = repo("docker build app", &[("app/Dockerfile", text)]);
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns);

    let dir = repo(
        "docker build --build-arg BASE=example/other:1 app",
        &[("app/Dockerfile", text)],
    );
    assert_eq!(when_moves(dir.path(), CI), Moved::Same);
    assert_eq!(when_moves(dir.path(), "example/other:1"), Moved::Reruns);

    for (command, text) in [
        ("docker build app", "ARG BASE\nFROM ${BASE}\n"),
        ("docker build --build-arg BASE app", text),
        // A base image from the environment, which the hash once left out.
        ("docker build --build-arg BASE=\"$BASE\" app", text),
        ("docker build app", "FROM example/ci:${TAG}\n"),
        ("docker build -f - app < app/Dockerfile", "FROM alpine\n"),
    ] {
        let dir = repo(command, &[("app/Dockerfile", text)]);
        assert_eq!(
            when_moves(dir.path(), CI),
            Moved::Unhashable,
            "{command}: {text}"
        );
    }
}

#[test]
fn a_compose_services_image_reruns_the_job_when_the_tag_moves() {
    let compose = "services:\n  test:\n    image: example/ci:latest\n    command: make test\n";
    for command in [
        "docker compose run --rm test",
        "docker compose up -d",
        "docker-compose up",
    ] {
        let dir = repo(command, &[("compose.yaml", compose)]);
        assert_eq!(when_moves(dir.path(), CI), Moved::Reruns, "{command}");
    }
}

/// Compose pulls a built service's `image:` first, and builds only when the pull fails, unless
/// `pull_policy` is `build`. The build's `FROM` counts either way.
#[test]
fn a_built_services_image_is_looked_up_unless_compose_only_builds_it() {
    let dockerfile = ("app/Dockerfile", "FROM example/ci:latest\n");
    let pulls = "services:\n  app:\n    image: example/app:latest\n    build: ./app\n";
    let dir = repo(
        "docker compose up -d",
        &[("compose.yaml", pulls), dockerfile],
    );
    assert_eq!(when_moves(dir.path(), "example/app:latest"), Moved::Reruns);
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns);

    let builds = "services:\n  app:\n    image: example/app:latest\n    pull_policy: build\n    \
                  build:\n      context: app\n      args:\n        UNUSED: 1\n";
    let dir = repo(
        "docker compose up -d",
        &[("compose.yaml", builds), dockerfile],
    );
    assert_eq!(when_moves(dir.path(), "example/app:latest"), Moved::Same);
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns);
}

#[test]
fn a_compose_image_with_a_variable_makes_the_job_always_run() {
    let compose = "services:\n  test:\n    image: example/ci:${TAG:-latest}\n";
    let dir = repo("docker compose run --rm test", &[("compose.yaml", compose)]);
    assert_eq!(when_moves(dir.path(), CI), Moved::Unhashable);
}
