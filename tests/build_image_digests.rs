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

/// A `FROM` pinned by tag and digest builds from the digest, whatever its tag points to now. A
/// registry that republishes the tag (a routine base-image rebuild) neither fails the hash nor
/// reruns the job. The reference's text is hashed, so editing the digest or the tag reruns it.
#[test]
fn a_from_by_tag_and_digest_is_hashed_by_its_text() {
    let pinned = |tag: &str, digit: char| {
        format!(
            "FROM example/ci:{tag}@sha256:{}\nRUN make\n",
            digit.to_string().repeat(64)
        )
    };
    let dir = repo("docker build app", &[("app/Dockerfile", &pinned("1", 'c'))]);
    assert_eq!(when_moves(dir.path(), "example/ci:1"), Moved::Same);
    let before = hash_with(dir.path(), "example/ci:1", 'a');
    for (tag, digit) in [("1", 'd'), ("2", 'c')] {
        write(dir.path(), "app/Dockerfile", &pinned(tag, digit));
        let status = cigen::git::command(dir.path())
            .args(["add", "-A"])
            .status()
            .unwrap();
        assert!(status.success());
        let after = hash_with(dir.path(), "example/ci:1", 'a');
        assert_ne!(after, before, "example/ci:{tag}@{digit}… kept the hash");
    }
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

/// A named build context replaces the `FROM` (or `--from`) of its name: an image context is
/// looked up by digest in place of the name, and any other kind holds files cigen doesn't follow.
#[test]
fn a_named_image_context_is_looked_up_in_place_of_its_name() {
    let dockerfile = ("app/Dockerfile", "FROM base\nCOPY --from=tools /t /t\n");
    let command = "docker buildx build --build-context base=docker-image://example/ci:latest \
                   --build-context=tools=docker-image://example/tools:1 app";
    let dir = repo(command, &[dockerfile]);
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns);
    assert_eq!(when_moves(dir.path(), "example/tools:1"), Moved::Reruns);
    assert_eq!(when_moves(dir.path(), "base"), Moved::Same);
    let dir = repo("true", &[dockerfile]);
    write(
        dir.path(),
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - uses: docker/build-push-action@v6\n            \
         with:\n              context: app\n              build-contexts: |\n                \
         base=docker-image://example/ci:latest\n                tools=docker-image://example/tools:1\n",
    );
    assert_eq!(
        when_moves(dir.path(), CI),
        Moved::Reruns,
        "build-push-action"
    );
    let compose = "services:\n  app:\n    pull_policy: build\n    build:\n      context: app\n      \
                   additional_contexts:\n        base: docker-image://example/ci:latest\n        \
                   tools: docker-image://example/tools:1\n";
    let dir = repo(
        "docker compose up",
        &[("compose.yaml", compose), dockerfile],
    );
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns, "compose");

    for command in [
        "docker buildx build --build-context base=./vendor app",
        "docker buildx build --build-context base=target:other app",
        "docker buildx build --build-context base=https://github.com/example/x.git app",
    ] {
        let dir = repo(command, &[("app/Dockerfile", "FROM base\n")]);
        assert_eq!(when_moves(dir.path(), CI), Moved::Unhashable, "{command}");
    }
}

/// `# syntax=` names the frontend image that parses the whole Dockerfile.
#[test]
fn the_syntax_frontend_is_looked_up() {
    let text =
        "# syntax=example/frontend:1\nFROM example/ci@sha256:".to_string() + &"c".repeat(64) + "\n";
    let dir = repo("docker build app", &[("app/Dockerfile", &text)]);
    assert_eq!(when_moves(dir.path(), "example/frontend:1"), Moved::Reruns);
    // BuildKit's `BUILDKIT_SYNTAX` build argument picks the frontend in its place.
    let dir = repo(
        "docker build --build-arg BUILDKIT_SYNTAX=example/frontend:2 app",
        &[("app/Dockerfile", &text)],
    );
    assert_eq!(when_moves(dir.path(), CI), Moved::Unhashable);
}

/// A stage's name counts only below the stage: above it, the name is the registry's image.
#[test]
fn a_stage_named_later_is_still_an_image_above_it() {
    let text = "FROM base\nRUN make\nFROM example/ci:latest AS base\n";
    let dir = repo("docker build app", &[("app/Dockerfile", text)]);
    assert_eq!(when_moves(dir.path(), "base"), Moved::Reruns);
}

/// `docker buildx bake` reads its targets from bake files cigen doesn't read.
#[test]
fn a_bake_runs_the_job_every_time() {
    for command in [
        "docker buildx bake",
        "docker buildx bake -f docker-bake.hcl app",
        "docker bake",
    ] {
        let dir = repo(command, &[("app/Dockerfile", "FROM example/ci:latest\n")]);
        assert_eq!(when_moves(dir.path(), CI), Moved::Unhashable, "{command}");
    }
}

/// Every file compose merges is read for images: the override file beside the default, each
/// `-f`, and `COMPOSE_FILE`. A `pull_policy` an override sets applies to the `image:` in the
/// file before it. A file cigen can't follow (`extends`, `include`) runs the job every time.
#[test]
fn every_compose_file_the_command_merges_is_read_for_images() {
    let image = "services:\n  test:\n    image: example/ci:latest\n";
    let other = "services:\n  db:\n    image: example/db:1\n";
    for (command, files) in [
        (
            "docker compose up",
            vec![("compose.yaml", other), ("compose.override.yaml", image)],
        ),
        (
            "docker compose -f a.yaml -f b.yaml up",
            vec![("a.yaml", other), ("b.yaml", image)],
        ),
    ] {
        let dir = repo(command, &files);
        assert_eq!(when_moves(dir.path(), CI), Moved::Reruns, "{command}");
    }
    // `COMPOSE_FILE` from the step's `env:`.
    let dir = repo("true", &[("a.yaml", other), ("b.yaml", image)]);
    write(
        dir.path(),
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: docker compose up\n            env:\n              \
         COMPOSE_FILE: a.yaml:b.yaml\n",
    );
    assert_eq!(when_moves(dir.path(), CI), Moved::Reruns, "COMPOSE_FILE");

    let builds = "services:\n  app:\n    image: example/app:latest\n    pull_policy: build\n    build: ./app\n";
    let pulls = "services:\n  app:\n    pull_policy: always\n";
    let dir = repo(
        "docker compose up",
        &[
            ("compose.yaml", builds),
            ("compose.override.yaml", pulls),
            ("app/Dockerfile", "FROM alpine\n"),
        ],
    );
    assert_eq!(when_moves(dir.path(), "example/app:latest"), Moved::Reruns);

    for files in [
        vec![
            (
                "compose.yaml",
                "services:\n  test:\n    extends: { file: base.yaml, service: test }\n",
            ),
            ("base.yaml", image),
        ],
        vec![
            ("compose.yaml", "include: [base.yaml]\nservices: {}\n"),
            ("base.yaml", image),
        ],
    ] {
        let dir = repo("docker compose up", &files);
        assert_eq!(when_moves(dir.path(), CI), Moved::Unhashable, "{files:?}");
    }
}

/// A `FROM` of a name `docker tag` gave builds on the tagged image (#831): the image it names is
/// looked up. A tag earlier in the same script may or may not have run by the build, so both
/// images count.
#[test]
fn a_from_of_a_retagged_name_follows_the_tag() {
    let dockerfile = [("app/Dockerfile", "FROM app:test\nRUN make\n")];
    let dir = repo_for("true", "github");
    write(
        dir.path(),
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: docker tag example/ci:1.4 app:test\n          - run: docker build app\n",
    );
    let earlier = repo("true", &dockerfile);
    std::fs::copy(
        dir.path().join("cigen.yml"),
        earlier.path().join("cigen.yml"),
    )
    .unwrap();
    let status = cigen::git::command(earlier.path())
        .args(["add", "-A"])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(when_moves(earlier.path(), "example/ci:1.4"), Moved::Reruns);
    assert_eq!(when_moves(earlier.path(), "app:test"), Moved::Same);
    let same = repo(
        "docker tag example/ci:1.4 app:test; docker build app",
        &dockerfile,
    );
    assert_eq!(when_moves(same.path(), "example/ci:1.4"), Moved::Reruns);
    assert_eq!(when_moves(same.path(), "app:test"), Moved::Reruns);
}
