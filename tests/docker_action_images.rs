//! A Docker action runs an image (known problem 44): a local action's `image: docker://…`, or
//! the images its Dockerfile builds on, and a step's own `uses: docker://…`. Each tag is looked
//! up by digest, so the job reruns when it moves; a digest-pinned reference isn't looked up; a
//! lookup that fails or a reference cigen can't read runs the job every time. A
//! `CIGEN_IMAGE_DIGESTS` file stands in for the registry.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const PINNED: &str =
    "example/base@sha256:1111111111111111111111111111111111111111111111111111111111111111";

/// A job running `uses`, with `files` written and committed.
fn repo(uses: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: {uses}\n"
    );
    repo.write("cigen.yml", &config)
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("initial");
    repo
}

/// `cigen hash --job test` with `digests` standing in for every registry.
fn hash(root: &Path, digests: serde_json::Value) -> String {
    let file = root.join(".git/digests.json");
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

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

#[derive(Debug, PartialEq, Eq)]
enum Moved {
    Reruns,
    Same,
    Unhashable,
}

/// What the job's hash does when `tag` moves to a new image.
fn when_moves(repo: &FixtureRepo, tag: &str) -> Moved {
    let at = |c: char| {
        hash(
            repo.path(),
            serde_json::json!({ tag: digest(c), "*": digest('f') }),
        )
    };
    let before = at('a');
    if before != at('a') {
        return Moved::Unhashable;
    }
    if before == at('b') {
        Moved::Same
    } else {
        Moved::Reruns
    }
}

fn docker_action(image: &str) -> String {
    format!("name: check\nruns:\n  using: docker\n  image: {image}\n")
}

#[test]
fn a_local_actions_dockerfile_from_reruns_the_job_when_its_tag_moves() {
    let repo = repo(
        "./.github/actions/check",
        &[
            (
                ".github/actions/check/action.yml",
                &docker_action("Dockerfile"),
            ),
            (
                ".github/actions/check/Dockerfile",
                "FROM example/base:latest\nCOPY run.sh /run.sh\n",
            ),
            (".github/actions/check/run.sh", "echo check\n"),
        ],
    );
    assert_eq!(when_moves(&repo, "example/base:latest"), Moved::Reruns);
    // `COPY --from` of another image, and a global `ARG`'s default.
    let repo = self::repo(
        "./.github/actions/check",
        &[
            (
                ".github/actions/check/action.yml",
                &docker_action("./Dockerfile"),
            ),
            (
                ".github/actions/check/Dockerfile",
                "ARG BASE=example/base:2\nFROM ${BASE}\nCOPY --from=example/tools:1 /bin/t /t\n",
            ),
        ],
    );
    assert_eq!(when_moves(&repo, "example/base:2"), Moved::Reruns);
    assert_eq!(when_moves(&repo, "example/tools:1"), Moved::Reruns);
    // A directory with a Dockerfile and no metadata.
    let repo = self::repo(
        "./.github/actions/check",
        &[(
            ".github/actions/check/Dockerfile",
            "FROM example/base:latest\n",
        )],
    );
    assert_eq!(when_moves(&repo, "example/base:latest"), Moved::Reruns);
}

#[test]
fn a_local_actions_docker_image_reruns_the_job_when_its_tag_moves() {
    let repo = repo(
        "./.github/actions/check",
        &[(
            ".github/actions/check/action.yml",
            &docker_action("docker://example/base:latest"),
        )],
    );
    assert_eq!(when_moves(&repo, "example/base:latest"), Moved::Reruns);
}

#[test]
fn a_steps_own_docker_image_reruns_the_job_when_its_tag_moves() {
    let repo = repo("docker://example/base:latest", &[]);
    assert_eq!(when_moves(&repo, "example/base:latest"), Moved::Reruns);
}

#[test]
fn a_digest_pinned_image_is_not_looked_up() {
    for repo in [
        repo(&format!("docker://{PINNED}"), &[]),
        repo(
            "./.github/actions/check",
            &[(
                ".github/actions/check/action.yml",
                &docker_action(&format!("docker://{PINNED}")),
            )],
        ),
        repo(
            "./.github/actions/check",
            &[
                (
                    ".github/actions/check/action.yml",
                    &docker_action("Dockerfile"),
                ),
                (
                    ".github/actions/check/Dockerfile",
                    &format!("FROM {PINNED}\n"),
                ),
            ],
        ),
    ] {
        // A registry that knows no image at all: only a lookup could fail.
        let none = serde_json::json!({});
        assert_eq!(hash(repo.path(), none.clone()), hash(repo.path(), none));
    }
}

/// A lookup that fails (a private image, no network) or a reference cigen can't read makes the
/// job run every time.
#[test]
fn a_failed_lookup_or_an_unreadable_image_runs_the_job_every_time() {
    let unknown = serde_json::json!({ "other/image:1": digest('a') });
    for repo in [
        repo("docker://example/private:1", &[]),
        repo(
            "./.github/actions/check",
            &[(
                ".github/actions/check/action.yml",
                &docker_action("docker://example/private:1"),
            )],
        ),
        repo(
            "./.github/actions/check",
            &[
                (
                    ".github/actions/check/action.yml",
                    &docker_action("Dockerfile"),
                ),
                (
                    ".github/actions/check/Dockerfile",
                    "FROM example/private:1\n",
                ),
            ],
        ),
    ] {
        assert_ne!(
            hash(repo.path(), unknown.clone()),
            hash(repo.path(), unknown.clone())
        );
    }
    for dockerfile in [
        "ARG BASE\nFROM ${BASE}\n",
        "FROM example/base:${TAG:-1}${X}\n",
    ] {
        let repo = repo(
            "./.github/actions/check",
            &[
                (
                    ".github/actions/check/action.yml",
                    &docker_action("Dockerfile"),
                ),
                (".github/actions/check/Dockerfile", dockerfile),
            ],
        );
        assert_eq!(
            when_moves(&repo, "example/base:1"),
            Moved::Unhashable,
            "{dockerfile}"
        );
    }
    let missing = repo(
        "./.github/actions/check",
        &[(
            ".github/actions/check/action.yml",
            &docker_action("Missing.Dockerfile"),
        )],
    );
    assert_eq!(when_moves(&missing, "example/base:1"), Moved::Unhashable);
}

/// The action's own files stay inputs beside its image.
#[test]
fn the_actions_own_files_stay_hashed() {
    let files = |script: &str| {
        [
            (
                ".github/actions/check/action.yml",
                docker_action("Dockerfile"),
            ),
            (
                ".github/actions/check/Dockerfile",
                "FROM example/base:latest\nCOPY run.sh /run.sh\n".to_string(),
            ),
            (".github/actions/check/run.sh", script.to_string()),
        ]
    };
    let hash_of = |script: &str| {
        let files = files(script);
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let repo = repo("./.github/actions/check", &files);
        hash(repo.path(), serde_json::json!({ "*": digest('f') }))
    };
    assert_ne!(hash_of("echo one\n"), hash_of("echo two\n"));
}
