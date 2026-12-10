//! #576: the local CI runner image (`docker/ci-runner`, built by `scripts/build-ci-runner.sh`
//! for `act`) installs the cigen release its `CIGEN_VERSION` names. Releases 0.3.0 and 0.4.0
//! didn't bump it, so `act` ran 0.2.1. A release bumps `Cargo.toml`'s version, and this fails
//! until the image's version matches.

#[test]
fn the_ci_runner_image_installs_this_release() {
    let dockerfile = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docker/ci-runner/Dockerfile"),
    )
    .unwrap();
    let pinned = (dockerfile.lines())
        .find_map(|line| line.trim().strip_prefix("ARG CIGEN_VERSION="))
        .expect("docker/ci-runner/Dockerfile has an `ARG CIGEN_VERSION=<version>` line");
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        pinned, version,
        "docker/ci-runner/Dockerfile installs cigen {pinned}, but this is {version}: set \
         `ARG CIGEN_VERSION={version}` and rebuild the image with scripts/build-ci-runner.sh"
    );
}
