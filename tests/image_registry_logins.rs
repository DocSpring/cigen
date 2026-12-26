//! #952: a private image's digest is looked up with the login the job pulls it with (its
//! `credentials`, read from the hash step's environment) or with Docker's own login (a
//! `config.json` entry or a credential helper). An image pinned by digest, with or without a
//! tag, is exact and never looked up. A login's secret is never printed.

mod support;

use support::fixture_repo::FixtureRepo;
use support::registry::{FakeRegistry, digest};

const PASSWORD: &str = "correct-horse-battery";

/// A `provider` project whose `test` job runs in `image` (a YAML value).
fn project(provider: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: {provider}\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: {image}\n        \
             inputs: ['src/**']\n        steps:\n          - run: echo tested\n"
        ),
    )
    .write("src/lib.rs", "one\n");
    repo.commit("initial");
    repo
}

/// `image: { name, credentials }` with the password from `$REG_PASSWORD`, as CircleCI writes it.
fn with_login(registry: &FakeRegistry, reference: &str) -> String {
    format!(
        "{{ name: '{}/{reference}', credentials: {{ username: bot, password: $REG_PASSWORD }} }}",
        registry.host
    )
}

/// `cigen hash --job test` with `env` and an empty Docker config of its own (unless `env` names
/// another), so the machine's own logins never count.
fn run(repo: &FixtureRepo, env: &[(&str, &str)]) -> std::process::Output {
    let docker = repo.path().join(".no-docker-config");
    std::fs::create_dir_all(&docker).unwrap();
    let mut command = support::cigen();
    command
        .args(["hash", "--job", "test"])
        .current_dir(repo.path())
        .env("CIGEN_IMAGE_DIGESTS", "")
        .env("DOCKER_CONFIG", &docker)
        .env_remove("REG_PASSWORD");
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().unwrap()
}

/// The hash and everything it printed, from a hash that must succeed.
fn hash(repo: &FixtureRepo, env: &[(&str, &str)]) -> (String, String) {
    let output = run(repo, env);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(output.status.success(), "{stdout}{stderr}");
    let hash = stdout.lines().last().unwrap().to_string();
    let log = format!("{stdout}{stderr}");
    assert!(!log.contains(PASSWORD), "the password was printed:\n{log}");
    (hash, log)
}

/// Whether two hashes in a row agree, so a pass can match and the job can skip.
fn skips(repo: &FixtureRepo, env: &[(&str, &str)]) -> (bool, String) {
    let (first, log) = hash(repo, env);
    let (second, _) = hash(repo, env);
    (first == second, log)
}

#[test]
fn a_private_image_resolves_with_the_jobs_login() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let repo = project("circleci", &with_login(&registry, "app:1"));
    let env = [("REG_PASSWORD", PASSWORD)];
    let (skipped, log) = skips(&repo, &env);
    assert!(skipped, "{log}");
    assert!(!log.contains("couldn't be resolved"), "{log}");
    let (before, _) = hash(&repo, &env);
    registry.set_digest(&digest('b'));
    assert_ne!(
        before,
        hash(&repo, &env).0,
        "a moved private tag reruns the job"
    );
}

#[test]
fn a_private_image_without_its_login_in_the_environment_runs_the_job() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let repo = project("circleci", &with_login(&registry, "app:1"));
    let (skipped, log) = skips(&repo, &[]);
    assert!(!skipped, "{log}");
    assert!(log.contains("`$REG_PASSWORD`"), "{log}");
    assert!(log.contains("isn't set"), "{log}");
}

#[test]
fn a_refused_login_runs_the_job_and_its_secret_is_never_printed() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let repo = project("circleci", &with_login(&registry, "app:1"));
    let wrong = "a-wrong-secret-value";
    let (skipped, log) = skips(&repo, &[("REG_PASSWORD", wrong)]);
    assert!(!skipped, "{log}");
    assert!(log.contains("refused the login"), "{log}");
    assert!(!log.contains(wrong), "{log}");
}

#[test]
fn a_registry_that_asks_for_the_login_itself_gets_it() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    registry.basic_only();
    let repo = project("circleci", &with_login(&registry, "app:1"));
    let (skipped, log) = skips(&repo, &[("REG_PASSWORD", PASSWORD)]);
    assert!(skipped, "{log}");
    assert!(registry.heads() >= 1, "{log}");
}

#[test]
fn a_github_login_from_the_jobs_env_resolves() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let image = format!(
        "{{ name: '{}/app:1', credentials: {{ username: bot, password: '${{{{ env.REG_PASSWORD }}}}' }} }}",
        registry.host
    );
    let repo = project("github", &image);
    let (skipped, log) = skips(&repo, &[("REG_PASSWORD", PASSWORD)]);
    assert!(skipped, "{log}");
}

#[test]
fn a_github_secret_cigen_cant_read_runs_the_job_and_says_why() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let image = format!(
        "{{ name: '{}/app:1', credentials: {{ username: bot, password: '${{{{ secrets.REG_PASSWORD }}}}' }} }}",
        registry.host
    );
    let repo = project("github", &image);
    let (skipped, log) = skips(&repo, &[("REG_PASSWORD", PASSWORD)]);
    assert!(!skipped, "{log}");
    assert!(log.contains("secrets.REG_PASSWORD"), "{log}");
}

/// A Docker config directory holding `config` as its `config.json`.
fn docker_config(repo: &FixtureRepo, config: &serde_json::Value) -> String {
    let dir = repo.path().join(".docker-config");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), config.to_string()).unwrap();
    dir.to_string_lossy().to_string()
}

#[test]
fn dockers_own_login_is_used_for_an_image_with_none_in_the_config() {
    use base64::Engine;
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let repo = project("circleci", &format!("'{}/app:1'", registry.host));
    let auth = base64::engine::general_purpose::STANDARD.encode(format!("bot:{PASSWORD}"));
    let dir = docker_config(
        &repo,
        &serde_json::json!({ "auths": { registry.host.clone(): { "auth": auth } } }),
    );
    let (skipped, log) = skips(&repo, &[("DOCKER_CONFIG", &dir)]);
    assert!(skipped, "{log}");
    assert!(!log.contains("couldn't be resolved"), "{log}");
}

#[cfg(unix)]
#[test]
fn a_docker_credential_helper_gives_the_login() {
    use std::os::unix::fs::PermissionsExt;
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let repo = project("circleci", &format!("'{}/app:1'", registry.host));
    let dir = docker_config(
        &repo,
        &serde_json::json!({ "credHelpers": { registry.host.clone(): "stub" } }),
    );
    let bin = repo.path().join(".helpers");
    std::fs::create_dir_all(&bin).unwrap();
    let helper = bin.join("docker-credential-stub");
    std::fs::write(
        &helper,
        format!(
            "#!/bin/sh\n[ \"$1\" = get ] || exit 1\nread server\n\
             printf '{{\"ServerURL\":\"%s\",\"Username\":\"bot\",\"Secret\":\"{PASSWORD}\"}}' \"$server\"\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let (skipped, log) = skips(&repo, &[("DOCKER_CONFIG", &dir), ("PATH", &path)]);
    assert!(skipped, "{log}");
}

/// A reference pinned by tag and digest runs the digest, so the digest is its identity. The
/// registry is never asked: a tag republished upstream, or one cigen couldn't look up, changes
/// nothing, and the hash never fails over it.
#[test]
fn a_tag_and_digest_is_hashed_by_its_digest_whatever_the_tag_points_to() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = project(
        "circleci",
        &format!("'{}/app:1@{}'", registry.host, digest('a')),
    );
    let (pinned, log) = hash(&repo, &[]);
    registry.set_digest(&digest('b'));
    let (republished, log2) = hash(&repo, &[]);
    assert_eq!(republished, pinned, "the tag moved upstream: {log2}");
    registry.require_login("bot", PASSWORD);
    let (unreadable, log3) = hash(&repo, &[]);
    assert_eq!(unreadable, pinned, "the tag can't be looked up: {log3}");
    assert_eq!(
        registry.heads(),
        0,
        "the registry was asked: {log}{log2}{log3}"
    );
}

/// The reference's text is what's hashed: a new digest reruns the job, and so does a new tag
/// over the same digest.
#[test]
fn a_new_digest_or_tag_in_the_pin_reruns_the_job() {
    let registry = FakeRegistry::start(&digest('a'));
    let pin = |tag: &str, digit: char| format!("'{}/app:{tag}@{}'", registry.host, digest(digit));
    let (before, _) = hash(&project("circleci", &pin("1", 'a')), &[]);
    for (tag, digit) in [("1", 'c'), ("2", 'a')] {
        let (after, log) = hash(&project("circleci", &pin(tag, digit)), &[]);
        assert_ne!(after, before, "app:{tag}@{digit}… kept the hash: {log}");
    }
    assert_eq!(registry.heads(), 0);
}

#[test]
fn a_digest_alone_is_exact_and_never_looked_up() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = project(
        "circleci",
        &format!("'{}/app@{}'", registry.host, digest('b')),
    );
    let (skipped, log) = skips(&repo, &[]);
    assert!(skipped, "{log}");
    assert_eq!(registry.heads(), 0, "{log}");
}

#[test]
fn a_login_never_goes_to_a_token_service_over_plain_http() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let Some(seen) = registry.realm_over_the_network() else {
        eprintln!("skipped: this machine has no non-loopback address");
        return;
    };
    let repo = project("circleci", &with_login(&registry, "app:1"));
    let (skipped, log) = skips(&repo, &[("REG_PASSWORD", PASSWORD)]);
    assert!(!skipped, "a login cigen won't send runs the job: {log}");
    assert!(log.contains("only over https"), "{log}");
    for request in seen.lock().unwrap().iter() {
        assert!(
            !request.to_ascii_lowercase().contains("authorization"),
            "{request}"
        );
    }
}

#[test]
fn a_github_secret_the_hash_step_was_given_resolves() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let secret = "${{ secrets.REG_PASSWORD }}";
    let image = format!(
        "{{ name: '{}/app:1', credentials: {{ username: bot, password: '{secret}' }} }}",
        registry.host
    );
    let repo = project("github", &image);
    let name = cigen::hashing::floating::login_variable(secret).unwrap();
    let (skipped, log) = skips(&repo, &[(name.as_str(), PASSWORD)]);
    assert!(skipped, "{log}");
    assert!(!log.contains("couldn't be resolved"), "{log}");
}
