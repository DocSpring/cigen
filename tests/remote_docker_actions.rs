//! A Docker action from another repository (#851): its ref resolves to a commit, but the image
//! it runs (`image: docker://x:tag` in its `action.yml`, or each image its Dockerfile builds
//! on) can move while the commit stays. cigen reads the action's files at the commit and looks
//! up each tag by digest. `CIGEN_ACTION_FILES`, `CIGEN_ACTION_REFS_FILE` and
//! `CIGEN_IMAGE_DIGESTS` stand in for the servers and registries.

mod support;

use support::fixture_repo::FixtureRepo;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const PINNED: &str =
    "example/base@sha256:1111111111111111111111111111111111111111111111111111111111111111";

/// A job whose one step uses an action, with the action files a test gives
/// (`owner/repo@commit` → path → text).
struct Project {
    repo: FixtureRepo,
}

impl Project {
    fn new(uses: &str, files: serde_json::Value) -> Self {
        let repo = FixtureRepo::new();
        repo.write(
            "cigen.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: {uses}\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
        repo.commit("initial");
        std::fs::write(repo.path().join(".git/files.json"), files.to_string()).unwrap();
        Self { repo }
    }

    /// `cigen hash --job test` with `acme/check@v1` at `tag_at` and `digests` for every
    /// registry, or the error it gives.
    fn hash_with(&self, tag_at: &str, digests: serde_json::Value, files: Option<&str>) -> String {
        let root = self.repo.path();
        let write = |name: &str, value: serde_json::Value| {
            let path = root.join(".git").join(name);
            std::fs::write(&path, value.to_string()).unwrap();
            format!("file://{}", path.display())
        };
        let refs = write("refs.json", serde_json::json!({ "acme/check@v1": tag_at }));
        let digests = write("digests.json", digests);
        let files = files.map_or_else(
            || format!("file://{}", root.join(".git/files.json").display()),
            str::to_string,
        );
        let output = support::cigen()
            .current_dir(root)
            .env("CIGEN_ACTION_FILES", files)
            .env("CIGEN_ACTION_REFS_FILE", refs)
            .env("CIGEN_IMAGE_DIGESTS", digests)
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn hash(&self, digests: serde_json::Value) -> String {
        self.hash_with(A, digests, None)
    }

    /// What the job's hash does when `tag` moves to a new image, with `acme/check@v1` at
    /// `tag_at`.
    fn when_moves_at(&self, tag_at: &str, tag: &str) -> Moved {
        let at = |c: char| {
            let digests = serde_json::json!({ tag: digest(c), "*": digest('f') });
            self.hash_with(tag_at, digests, None)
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

    fn when_moves(&self, tag: &str) -> Moved {
        self.when_moves_at(A, tag)
    }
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

fn docker(image: &str) -> String {
    format!("name: check\nruns:\n  using: docker\n  image: {image}\n")
}

#[test]
fn a_remote_actions_docker_image_reruns_the_job_when_its_tag_moves() {
    let project = Project::new(
        &format!("acme/check@{A}"),
        serde_json::json!({ format!("acme/check@{A}"): {
            "action.yml": docker("docker://example/base:latest"),
        }}),
    );
    assert_eq!(project.when_moves("example/base:latest"), Moved::Reruns);
}

#[test]
fn a_remote_actions_dockerfile_reruns_the_job_when_a_tag_it_builds_on_moves() {
    // An action in a directory of its repository, whose Dockerfile is in a sibling directory.
    let project = Project::new(
        &format!("acme/check/actions/lint@{A}"),
        serde_json::json!({ format!("acme/check@{A}"): {
            "actions/lint/action.yml": docker("../shared/Dockerfile"),
            "actions/shared/Dockerfile": "ARG BASE=example/base:2\nFROM ${BASE}\nCOPY --from=example/tools:1 /t /t\n",
        }}),
    );
    assert_eq!(project.when_moves("example/base:2"), Moved::Reruns);
    assert_eq!(project.when_moves("example/tools:1"), Moved::Reruns);
    assert_eq!(project.when_moves("example/other:1"), Moved::Same);
    // A repository with a Dockerfile and no `action.yml`.
    let project = Project::new(
        &format!("acme/check@{A}"),
        serde_json::json!({ format!("acme/check@{A}"): {
            "Dockerfile": "FROM example/base:latest\n",
        }}),
    );
    assert_eq!(project.when_moves("example/base:latest"), Moved::Reruns);
}

/// A tag's files are read at the commit it points to now: moving the tag to a commit whose
/// image is another reads that one.
#[test]
fn a_tag_reads_the_files_at_its_commit() {
    let project = Project::new(
        "acme/check@v1",
        serde_json::json!({
            format!("acme/check@{A}"): { "action.yml": docker("docker://example/one:1") },
            format!("acme/check@{B}"): { "action.yml": docker("docker://example/two:1") },
        }),
    );
    assert_eq!(project.when_moves_at(A, "example/one:1"), Moved::Reruns);
    assert_eq!(project.when_moves_at(A, "example/two:1"), Moved::Same);
    assert_eq!(project.when_moves_at(B, "example/two:1"), Moved::Reruns);
    assert_eq!(project.when_moves_at(B, "example/one:1"), Moved::Same);
    // The tag moving reruns the job too, whatever the image does.
    let fixed = serde_json::json!({ "*": digest('f') });
    assert_ne!(
        project.hash_with(A, fixed.clone(), None),
        project.hash_with(B, fixed, None)
    );
}

/// A Node action, or an image pinned by digest, needs no image lookup: a registry that knows
/// no image at all leaves the hash the same.
#[test]
fn a_node_action_or_a_digest_pinned_image_is_not_looked_up() {
    let none = serde_json::json!({});
    for files in [
        serde_json::json!({ "*": { "action.yml": "runs:\n  using: node20\n  main: index.js\n" } }),
        serde_json::json!({ "*": { "action.yml": docker(&format!("docker://{PINNED}")) } }),
        serde_json::json!({ "*": {
            "action.yml": docker("Dockerfile"),
            "Dockerfile": format!("FROM {PINNED}\n"),
        }}),
    ] {
        let project = Project::new(&format!("acme/check@{A}"), files);
        assert_eq!(project.hash(none.clone()), project.hash(none.clone()));
    }
}

/// A file that can't be fetched or read, or an image that can't be looked up, runs the job
/// every time.
#[test]
fn what_cigen_cant_read_or_look_up_runs_the_job_every_time() {
    let unhashable = |files: serde_json::Value| {
        let project = Project::new(&format!("acme/check@{A}"), files);
        project.when_moves("example/base:1")
    };
    for files in [
        // No action.yml, action.yaml or Dockerfile.
        serde_json::json!({ "*": {} }),
        serde_json::json!({ "*": { "action.yml": docker("Missing.Dockerfile") } }),
        serde_json::json!({ "*": { "action.yml": docker("../../Dockerfile") } }),
        serde_json::json!({ "*": { "action.yml": "runs: [" } }),
        serde_json::json!({ "*": { "action.yml": docker("Dockerfile"), "Dockerfile": "ARG BASE\nFROM ${BASE}\n" } }),
    ] {
        assert_eq!(unhashable(files.clone()), Moved::Unhashable, "{files}");
    }
    // A fetch that fails.
    let project = Project::new(&format!("acme/check@{A}"), serde_json::json!({}));
    let digests = serde_json::json!({ "*": digest('f') });
    let broken = Some("file:///nonexistent/action-files.json");
    assert_ne!(
        project.hash_with(A, digests.clone(), broken),
        project.hash_with(A, digests, broken)
    );
    // A lookup that fails (a private image, no network).
    let project = Project::new(
        &format!("acme/check@{A}"),
        serde_json::json!({ "*": { "action.yml": docker("docker://example/private:1") } }),
    );
    let unknown = serde_json::json!({ "other/image:1": digest('a') });
    assert_ne!(project.hash(unknown.clone()), project.hash(unknown));
}
