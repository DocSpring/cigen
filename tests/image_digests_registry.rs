//! How `cigen hash` treats each answer a registry can give a tag's lookup. Only a `200` with a
//! `Docker-Content-Digest` is a digest; every refusal or broken answer makes the job run (a hash
//! used once), even when it carries a digest, so a private image that a runner pulls with
//! credentials can never skip on a digest cigen didn't read.

mod support;

use support::fixture_repo::FixtureRepo;
use support::registry::{Answer, FakeRegistry, digest};

/// A project whose `test` job runs in `image`, with the `services` module's postgres at
/// `service` when one is given.
fn project(image: &str, service: Option<&str>) -> FixtureRepo {
    let modules = service
        .map(|service| {
            format!(
                "        modules:\n          - services: {{ postgres: {{ image: '{service}' }} }}\n"
            )
        })
        .unwrap_or_default();
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: {image}\n{modules}        \
             inputs: ['src/**']\n        steps:\n          - run: echo tested\n"
        ),
    )
    .write("src/lib.rs", "one\n");
    repo.commit("initial");
    repo
}

/// `cigen hash --job test`, asking real (fake) registries: `(hash, everything it printed)`.
fn hash(repo: &FixtureRepo) -> (String, String) {
    let output = support::cigen()
        .args(["hash", "--job", "test"])
        .current_dir(repo.path())
        .env("CIGEN_IMAGE_DIGESTS", "")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(output.status.success(), "{stderr}");
    let hash = stdout.lines().last().unwrap().to_string();
    (hash, format!("{stdout}{stderr}"))
}

#[test]
fn every_refusal_or_broken_answer_runs_the_job() {
    for answer in [
        Answer::Status(401),
        Answer::Status(403),
        Answer::Status(404),
        Answer::Status(429),
        Answer::Status(500),
        Answer::NoDigestHeader,
        Answer::NoToken,
    ] {
        let registry = FakeRegistry::start(&digest('a'));
        registry.answer(answer);
        let repo = project(&format!("{}/app:latest", registry.host), None);
        let (first, log) = hash(&repo);
        let (second, _) = hash(&repo);
        assert_ne!(first, second, "{answer:?} must make the job run\n{log}");
        assert!(log.contains("couldn't be resolved"), "{answer:?}\n{log}");
        assert!(log.contains("pin it by digest"), "{answer:?}\n{log}");
    }
}

#[test]
fn a_digest_answer_is_stable_and_asks_for_every_manifest_kind() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = project(&format!("{}/app:latest", registry.host), None);
    let (first, log) = hash(&repo);
    assert_eq!(first, hash(&repo).0, "{log}");
    registry.set_digest(&digest('b'));
    assert_ne!(first, hash(&repo).0, "a moved tag reruns the job");
    let accept = &registry.accepts()[0];
    for kind in [
        "application/vnd.oci.image.index.v1+json",
        "application/vnd.docker.distribution.manifest.list.v2+json",
        "application/vnd.oci.image.manifest.v1+json",
        "application/vnd.docker.distribution.manifest.v2+json",
    ] {
        assert!(accept.contains(kind), "{accept}");
    }
}

#[test]
fn a_registry_reachable_only_over_ipv6_still_resolves() {
    let Some(registry) = FakeRegistry::start_on_localhost("[::1]:0", &digest('a')) else {
        eprintln!("skipped: this machine has no IPv6 loopback");
        return;
    };
    let repo = project(&format!("{}/app:latest", registry.host), None);
    let (first, log) = hash(&repo);
    assert!(!log.contains("couldn't be resolved"), "{log}");
    assert_eq!(first, hash(&repo).0);
    assert!(registry.heads() >= 1);
}

/// The IPv6 registry's port refuses connections on `127.0.0.1` for as long as it runs, so no other
/// test's server there can answer in its place (a `401` from one once failed the test above).
#[test]
fn an_ipv6_registries_port_refuses_connections_on_ipv4() {
    let Some(registry) = FakeRegistry::start_on_localhost("[::1]:0", &digest('a')) else {
        eprintln!("skipped: this machine has no IPv6 loopback");
        return;
    };
    let port = registry.host.rsplit(':').next().unwrap();
    let error = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap_err();
    assert_eq!(
        error.kind(),
        std::io::ErrorKind::ConnectionRefused,
        "{error}"
    );
    assert!(
        std::net::TcpListener::bind(format!("127.0.0.1:{port}")).is_err(),
        "another server can take the port on 127.0.0.1"
    );
}

#[test]
fn a_service_modules_image_tag_that_moves_reruns_the_job() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = project(
        "ubuntu-latest",
        Some(&format!("{}/postgres:17", registry.host)),
    );
    let (first, log) = hash(&repo);
    assert_eq!(first, hash(&repo).0, "{log}");
    registry.set_digest(&digest('b'));
    assert_ne!(first, hash(&repo).0, "the service's tag moved");
}
