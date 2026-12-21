use super::*;

fn parsed(reference: &str) -> (String, String, String) {
    let image = ImageRef::parse(reference).unwrap().expect("a tag");
    (image.registry, image.name, image.tag)
}

fn strings(registry: &str, name: &str, tag: &str) -> (String, String, String) {
    (registry.to_string(), name.to_string(), tag.to_string())
}

#[test]
fn references_parse_the_way_docker_reads_them() {
    assert_eq!(
        parsed("rust:latest"),
        strings(DOCKER_HUB, "library/rust", "latest")
    );
    assert_eq!(
        parsed("rust"),
        strings(DOCKER_HUB, "library/rust", "latest")
    );
    assert_eq!(
        parsed("cimg/node:22.12.0"),
        strings(DOCKER_HUB, "cimg/node", "22.12.0")
    );
    assert_eq!(
        parsed("ghcr.io/jqlang/jq:1.7"),
        strings("ghcr.io", "jqlang/jq", "1.7")
    );
    assert_eq!(
        parsed("127.0.0.1:5000/app:latest"),
        strings("127.0.0.1:5000", "app", "latest")
    );
    assert_eq!(
        parsed("localhost/team/app"),
        strings("localhost", "team/app", "latest")
    );
    // Docker Hub's other names, with `library/` for an official image.
    for name in ["docker.io", "index.docker.io", "registry.hub.docker.com"] {
        assert_eq!(
            parsed(&format!("{name}/rust:1.91")),
            strings(DOCKER_HUB, "library/rust", "1.91"),
            "{name}"
        );
        assert_eq!(
            parsed(&format!("{name}/library/rust")),
            strings(DOCKER_HUB, "library/rust", "latest"),
            "{name}"
        );
        assert_eq!(
            parsed(&format!("{name}/cimg/node:22.12.0")),
            strings(DOCKER_HUB, "cimg/node", "22.12.0"),
            "{name}"
        );
    }
    // A port isn't a tag.
    assert_eq!(
        parsed("registry.example.com:5000/app"),
        strings("registry.example.com:5000", "app", "latest")
    );
}

#[test]
fn a_digest_is_exact_and_garbage_is_an_error() {
    let hex = "0123456789abcdef".repeat(4);
    assert_eq!(
        ImageRef::parse(&format!("postgres:17@sha256:{hex}")).unwrap(),
        None
    );
    assert_eq!(
        ImageRef::parse(&format!("redis@sha256:{hex}")).unwrap(),
        None
    );
    // Only a whole sha256 digest is exact: anything else is an error, so the job runs.
    assert!(ImageRef::parse("foo@bar").is_err());
    assert!(ImageRef::parse("redis@sha256:abc").is_err());
    assert!(ImageRef::parse(&format!("redis@sha512:{hex}")).is_err());
    assert!(ImageRef::parse("Rust:latest").is_err(), "uppercase");
    assert!(ImageRef::parse("rust:").is_err(), "an empty tag");
    assert!(ImageRef::parse("").is_err());
    assert!(ImageRef::parse("rust:lat est").is_err());
}

#[test]
fn a_registry_on_this_machine_is_reached_over_http() {
    let base = |reference| ImageRef::parse(reference).unwrap().unwrap().base_url();
    assert_eq!(base("127.0.0.1:5000/app"), "http://127.0.0.1:5000");
    assert_eq!(base("localhost:5000/app"), "http://localhost:5000");
    assert_eq!(base("ghcr.io/a/b"), "https://ghcr.io");
    assert_eq!(base("rust"), "https://registry-1.docker.io");
}

#[test]
fn bearer_challenges_parse_with_commas_inside_quotes() {
    let challenge = bearer_challenge(
        r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io",scope="repository:library/rust:pull""#,
    )
    .unwrap();
    assert_eq!(challenge["realm"], "https://auth.docker.io/token");
    assert_eq!(challenge["service"], "registry.docker.io");
    assert_eq!(challenge["scope"], "repository:library/rust:pull");

    let challenge =
        bearer_challenge(r#"bearer realm="https://r/t", scope="repository:a/b:pull,push""#)
            .unwrap();
    assert_eq!(challenge["scope"], "repository:a/b:pull,push");
    assert!(!challenge.contains_key("service"));

    assert_eq!(bearer_challenge(r#"Basic realm="registry""#), None);
    assert_eq!(bearer_challenge(r#"Bearer service="x""#), None, "no realm");
}

#[test]
fn a_token_comes_as_token_or_access_token() {
    assert_eq!(token_from(r#"{"token":"abc"}"#).unwrap(), "abc");
    assert_eq!(token_from(r#"{"access_token":"def"}"#).unwrap(), "def");
    assert!(token_from(r#"{"token":""}"#).is_err());
    assert!(token_from("not json").is_err());
}

#[test]
fn a_digest_pinned_image_resolves_to_itself_from_every_source() {
    for source in [
        Source::Live,
        Source::Fixed {
            channels: Default::default(),
        },
    ] {
        let reference = format!("redis@sha256:{}", "a".repeat(64));
        let resolution = resolve(&reference, None, &source);
        assert_eq!(resolution.value, reference);
    }
}

#[test]
fn replay_uses_an_image_tag_once_unless_it_assumes_tags_are_fixed() {
    let as_of = |channels: super::super::ReplayChannels| Source::AsOf {
        date: "2026-01-01".to_string(),
        channels: std::rc::Rc::new(channels),
    };
    let once = resolve("rust:latest", None, &as_of(Default::default()));
    let again = resolve("rust:latest", None, &as_of(Default::default()));
    assert_ne!(once.value, again.value, "a value used once");
    let fixed = resolve(
        "rust:latest",
        None,
        &as_of(super::super::ReplayChannels::assuming_fixed_images()),
    );
    assert_eq!(fixed.value, "not resolved");
}

#[test]
fn only_a_tag_and_a_digest_together_are_a_pin_to_check() {
    let digest = format!("sha256:{}", "a".repeat(64));
    let (tagged, image, pin) =
        ImageRef::tag_and_digest(&format!("ghcr.io/example/ci:1.4@{digest}"))
            .expect("a tag and a digest");
    assert_eq!(tagged, "ghcr.io/example/ci:1.4");
    assert_eq!(
        (image.registry.as_str(), image.tag.as_str()),
        ("ghcr.io", "1.4")
    );
    assert_eq!(pin, digest);
    // A digest alone, or behind a registry's port, names no tag.
    assert!(ImageRef::tag_and_digest(&format!("ghcr.io/example/ci@{digest}")).is_none());
    assert!(ImageRef::tag_and_digest(&format!("127.0.0.1:5000/app@{digest}")).is_none());
    assert!(ImageRef::tag_and_digest("rust:1.91").is_none());
    assert!(ImageRef::tag_and_digest("rust:1.91@sha256:short").is_none());
}
