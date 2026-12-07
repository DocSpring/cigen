//! Image tags in `cigen replay`: no registry keeps a tag's past digests, so by default a job that
//! runs in an image by tag counts as running on every commit (a lower bound), and
//! `--assume-fixed-images` counts the tag as never changing (an upper bound). Docker Hub's last
//! push date for the tag goes in that note.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, notes, report};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

/// Three commits that change only the README, with `test` in `image`.
fn history(image: &str) -> FixtureRepo {
    history_of(&format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: {image}\n        \
         inputs: ['src/**']\n        steps:\n          - run: echo tested\n"
    ))
}

/// Three commits of `config` that change only the README.
fn history_of(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    for (day, text) in [(1, "v2"), (2, "v3")] {
        repo.write("README.md", text);
        repo.commit_at(&format!("c{}", day + 1), START + day * DAY);
    }
    repo
}

/// A Docker Hub API stand-in that says `library/rust:latest` was last pushed at `pushed`.
fn hub(pushed: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let tags = dir
        .path()
        .join("v2/namespaces/library/repositories/rust/tags");
    std::fs::create_dir_all(&tags).unwrap();
    std::fs::write(
        tags.join("latest"),
        format!("{{\"name\":\"latest\",\"tag_last_pushed\":\"{pushed}\"}}"),
    )
    .unwrap();
    dir
}

#[test]
fn a_job_in_an_image_tag_runs_on_every_commit_unless_tags_are_assumed_fixed() {
    let repo = history("rust:latest");
    let hub = hub("2026-01-02T10:00:00.000000Z");
    let api = format!("file://{}", hub.path().display());
    let env = [("CIGEN_DOCKER_HUB_API", api.as_str())];

    let lower = report(repo.path(), &["--last", "3"], &env);
    assert_eq!(counts(&lower, "test"), (3, 0), "{lower}");
    assert_eq!(lower["jobs"]["test"]["always_runs"], true, "{lower}");
    let text = notes(&lower);
    assert!(
        text.contains("test run in or beside images by tag (rust:latest)"),
        "{text}"
    );
    assert!(text.contains("--assume-fixed-images"), "{text}");

    let upper = report(repo.path(), &["--last", "3", "--assume-fixed-images"], &env);
    assert_eq!(counts(&upper, "test"), (1, 2), "{upper}");
    assert_eq!(upper["model"]["assume_fixed_images"], true);
    let text = notes(&upper);
    assert!(
        text.contains("treated as never changing (`--assume-fixed-images`)"),
        "{text}"
    );
    assert!(
        text.contains("Docker Hub last pushed rust:latest on 2026-01-02"),
        "{text}"
    );
}

#[test]
fn a_tag_last_pushed_before_the_range_gets_no_push_note() {
    let repo = history("rust:latest");
    let hub = hub("2025-06-01T00:00:00Z");
    let api = format!("file://{}", hub.path().display());
    let upper = report(
        repo.path(),
        &["--last", "3", "--assume-fixed-images"],
        &[("CIGEN_DOCKER_HUB_API", api.as_str())],
    );
    let text = notes(&upper);
    assert!(text.contains("treated as never changing"), "{text}");
    assert!(!text.contains("last pushed"), "{text}");
}

#[test]
fn a_digest_pinned_image_skips_in_replay() {
    let repo = history(&format!("rust:latest@sha256:{}", "a".repeat(64)));
    let lower = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&lower, "test"), (1, 2), "{lower}");
    assert!(!notes(&lower).contains("images by tag"));
}

/// A matrix job with Windows entries and an image tag (a `postgres:16` service): the tag already
/// counts every entry as always running, so the Windows entries mustn't be counted again.
#[test]
fn a_matrix_job_with_an_image_tag_counts_each_entry_as_always_running_once() {
    let repo = history_of(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: '${{ matrix.os }}'\n        inputs: ['src/**']\n        github:\n          \
         strategy:\n            matrix:\n              os: [ubuntu-latest, windows-latest]\n          \
         services:\n            postgres:\n              image: postgres:16\n        \
         steps:\n          - run: echo tested\n",
    );
    let report = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&report, "test"), (6, 0), "{report}");
    assert_eq!(report["jobs"]["test"]["always_runs"], true, "{report}");
}

/// An action by tag or branch counts as an image tag does: no server keeps where a ref pointed.
/// One pinned to a commit skips as usual.
#[test]
fn a_job_with_an_action_by_tag_runs_on_every_commit_unless_assumed_fixed() {
    let config = |uses: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - uses: {uses}\n          - run: echo tested\n"
        )
    };
    let repo = history_of(&config("acme/setup-thing@v1"));
    let lower = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&lower, "test"), (3, 0), "{lower}");
    assert_eq!(lower["jobs"]["test"]["always_runs"], true, "{lower}");
    let text = notes(&lower);
    assert!(
        text.contains("test use actions by tag or branch (acme/setup-thing@v1)"),
        "{text}"
    );

    let upper = report(repo.path(), &["--last", "3", "--assume-fixed-images"], &[]);
    assert_eq!(counts(&upper, "test"), (1, 2), "{upper}");
    assert!(
        notes(&upper).contains("image tags and action refs of test (acme/setup-thing@v1)"),
        "{upper}"
    );

    let pinned = history_of(&config(&format!("acme/setup-thing@{}", "1".repeat(40))));
    let pinned = report(pinned.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&pinned, "test"), (1, 2), "{pinned}");
}
