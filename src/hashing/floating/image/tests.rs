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
    // A port isn't a tag.
    assert_eq!(
        parsed("registry.example.com:5000/app"),
        strings("registry.example.com:5000", "app", "latest")
    );
}

#[test]
fn a_digest_is_exact_and_garbage_is_an_error() {
    assert_eq!(ImageRef::parse("postgres:17@sha256:abc").unwrap(), None);
    assert_eq!(ImageRef::parse("redis@sha256:abc").unwrap(), None);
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
        let resolution = resolve("redis@sha256:abc", &source);
        assert_eq!(resolution.value, "redis@sha256:abc");
    }
}

#[test]
fn replay_uses_an_image_tag_once_unless_it_assumes_tags_are_fixed() {
    let as_of = |channels: super::super::ReplayChannels| Source::AsOf {
        date: "2026-01-01".to_string(),
        channels: std::rc::Rc::new(channels),
    };
    let once = resolve("rust:latest", &as_of(Default::default()));
    let again = resolve("rust:latest", &as_of(Default::default()));
    assert_ne!(once.value, again.value, "a value used once");
    let fixed = resolve(
        "rust:latest",
        &as_of(super::super::ReplayChannels::assuming_fixed_images()),
    );
    assert_eq!(fixed.value, "not resolved");
}
