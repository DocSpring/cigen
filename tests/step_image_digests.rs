//! An image a step starts a container from (#807): `docker run example/ci:latest make test`
//! runs whatever image the tag points to when the job runs, so the job's hash covers the digest
//! the registry gives for it, as it covers the job's own image. Each case swaps the digest behind
//! the tag (a `CIGEN_IMAGE_DIGESTS` file stands in for the registry) and asserts what the hash
//! does.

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

fn when_the_tag_moves(command: &str, provider: &str) -> Moved {
    when_moves(&repo_for(command, provider), "example/ci:latest")
}

/// What the job's hash does when `tag` moves to a new image.
fn when_moves(dir: &tempfile::TempDir, tag: &str) -> Moved {
    let before = hash_with(dir.path(), tag, 'a');
    if before != hash_with(dir.path(), tag, 'a') {
        return Moved::Unhashable;
    }
    if before == hash_with(dir.path(), tag, 'b') {
        Moved::Same
    } else {
        Moved::Reruns
    }
}

#[test]
fn a_container_started_from_a_tag_reruns_the_job_when_the_tag_moves() {
    for command in [
        // `docker run` pulls a tag it doesn't have: no pull is needed before it.
        "docker run example/ci:latest make test",
        "docker pull example/ci:latest && docker run --rm example/ci:latest make test",
        "docker run --rm -it -e CI=1 -v ./app:/w example/ci:latest sh /w/run.sh",
        "docker create --name ci example/ci:latest && docker start -a ci",
        "docker container run --rm example/ci:latest make test",
        "podman run --rm example/ci:latest make test",
        "sudo docker run --rm example/ci:latest make test",
        // A command substitution and a shell's `-c` text run too.
        "CID=$(docker run -d example/ci:latest sleep 600)",
        "echo \"$(docker run --rm example/ci:latest make test)\"",
        "sh -c 'docker run --rm example/ci:latest make test'",
    ] {
        for provider in ["github", "circleci"] {
            assert_eq!(
                when_the_tag_moves(command, provider),
                Moved::Reruns,
                "{provider}: {command}"
            );
        }
    }
}

/// A reference pinned by digest is the image itself: the registry isn't asked, and the hash
/// covers the reference's text with the step.
#[test]
fn a_container_started_by_digest_keeps_its_hash() {
    let pinned = format!("example/ci@sha256:{}", "c".repeat(64));
    let command = format!("docker run --rm {pinned} make test");
    assert_eq!(when_the_tag_moves(&command, "github"), Moved::Same);
}

/// Pulling, tagging and pushing start no container: the image's contents reach nothing the job
/// runs, so the tag isn't hashed.
#[test]
fn pulling_tagging_and_pushing_alone_leave_the_hash_as_it_was() {
    let command = "docker pull example/ci:latest && docker tag example/ci:latest example/ci:v1 \
                   && docker push example/ci:v1";
    assert_eq!(when_the_tag_moves(command, "github"), Moved::Same);
}

/// A reference cigen can't see the whole of, or a run whose options it can't read, could start
/// any image: the job always runs.
#[test]
fn an_image_cigen_cant_see_makes_the_job_always_run() {
    for command in [
        r#"docker run --rm "example/ci:$TAG" make test"#,
        "docker run --rm example/ci:`cat tag` make test",
        "docker run --some-new-flag example/ci:latest make test",
    ] {
        assert_eq!(
            when_the_tag_moves(command, "github"),
            Moved::Unhashable,
            "{command}"
        );
    }
}

/// `cigen validate` names the step and says why, under strict reading.
#[test]
fn strict_reading_refuses_an_image_cigen_cant_see() {
    let dir = repo_for(r#"docker run --rm "example/ci:$TAG" make test"#, "github");
    let output = support::cigen()
        .current_dir(dir.path())
        .arg("validate")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("an image a container runs from by a reference cigen can't see"),
        "{stderr}"
    );
}

/// A repository whose jobs are `jobs`, the YAML under `jobs:`, with `app/run.sh` to build.
fn repo_with(jobs: &str) -> tempfile::TempDir {
    let dir = repo_for("true", "github");
    write(
        dir.path(),
        "cigen.yml",
        &format!("provider: github\nworkflows:\n  ci:\n    jobs:\n{jobs}"),
    );
    let status = cigen::git::command(dir.path())
        .args(["add", "-A"])
        .status()
        .unwrap();
    assert!(status.success());
    dir
}

/// A container started from the image a build earlier in the job tags runs the build's output,
/// which the build's context covers: the registry isn't asked about the tag, and a change to the
/// context reruns the job.
#[test]
fn a_container_started_from_an_image_the_job_built_follows_the_build() {
    for command in [
        "docker build -t app app && docker run --rm app sh /run.sh",
        "docker build -t docker.io/library/app:latest app && docker run --rm app:latest sh /run.sh",
        "docker buildx build --load --tag=app app; docker run --rm docker.io/app sh /run.sh",
    ] {
        let dir = repo_for(command, "github");
        assert_eq!(when_moves(&dir, "app"), Moved::Same, "{command}");
        let before = support::container_mounts::hash(dir.path());
        write(dir.path(), "app/run.sh", "echo two\n");
        assert_ne!(
            before,
            support::container_mounts::hash(dir.path()),
            "{command}"
        );
    }
}

/// A build in an earlier step of the job counts too.
#[test]
fn a_build_in_an_earlier_step_counts() {
    let dir = repo_with(
        "      test:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: docker build -t app app\n          - run: docker run --rm app sh /run.sh\n",
    );
    assert_eq!(when_moves(&dir, "app"), Moved::Same);
}

/// With no build of the tag before the run, or a build of another tag, the run pulls the tag
/// from its registry, so the tag is looked up. A build after the run doesn't count.
#[test]
fn a_tag_no_earlier_build_makes_comes_from_its_registry() {
    for command in [
        "docker run --rm app sh /run.sh",
        "docker build -t other app && docker run --rm app sh /run.sh",
        "docker build -t app:v1 app && docker run --rm app sh /run.sh",
        "docker run --rm app sh /run.sh && docker build -t app app",
    ] {
        let dir = repo_for(command, "github");
        assert_eq!(when_moves(&dir, "app"), Moved::Reruns, "{command}");
    }
}

/// A build in another job doesn't count: the job that needs it runs on its own machine, so
/// `docker run app` there pulls `app` from the registry.
#[test]
fn a_build_in_a_needed_job_doesnt_count() {
    let dir = repo_with(
        "      build:\n        image: rust:latest\n        inputs: ['app/**']\n        steps:\n          \
         - run: docker build -t app app\n      test:\n        image: rust:latest\n        needs: [build]\n        \
         inputs: ['src/**']\n        steps:\n          - run: docker run --rm app sh /run.sh\n",
    );
    assert_eq!(when_moves(&dir, "app"), Moved::Reruns);
}
