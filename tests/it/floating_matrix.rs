//! A cigen `matrix:` job whose rust module takes `toolchain: '${{ matrix.rust }}'` resolves each
//! instance's channel when hashing (#46 with #47): a new stable release reruns the `stable`
//! instance, and an instance pinned to an exact version keeps its hash.

use crate::support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        matrix:
          rust: [stable, '1.80.0']
        inputs: ['src/**']
        modules:
          - rust: { toolchain: '${{ matrix.rust }}' }
        steps:
          - run: cargo test
",
    )
    .write("Cargo.toml", "[package]\nname = \"demo\"\n")
    .write("src/lib.rs", "v1");
    repo.commit("c1");
    repo
}

fn publish_stable(dist: &Path, sha: &str) {
    std::fs::create_dir_all(dist.join("dist")).unwrap();
    std::fs::write(
        dist.join("dist/channel-rust-stable.toml.sha256"),
        format!("{sha}  channel-rust-stable.toml\n"),
    )
    .unwrap();
}

fn hash(repo: &Path, dist: &Path, rust: &str) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "test", "--matrix"])
        .arg(format!(r#"{{"rust":"{rust}"}}"#))
        .current_dir(repo)
        .env("CIGEN_RUST_DIST_URL", format!("file://{}", dist.display()))
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn a_stable_release_reruns_the_stable_instance_alone() {
    let repo = project();
    let dist = tempfile::tempdir().unwrap();
    publish_stable(dist.path(), SHA_A);
    let stable = hash(repo.path(), dist.path(), "stable");
    let pinned = hash(repo.path(), dist.path(), "1.80.0");
    assert_eq!(hash(repo.path(), dist.path(), "stable"), stable);

    publish_stable(dist.path(), SHA_B);
    assert_ne!(
        hash(repo.path(), dist.path(), "stable"),
        stable,
        "a new stable release must rerun the stable instance"
    );
    assert_eq!(hash(repo.path(), dist.path(), "1.80.0"), pinned);
}
