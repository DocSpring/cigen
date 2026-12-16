use super::paths::words;
use super::{derive, project_path, resolves_action_refs};
use crate::schema::{CigenConfig, Job};

#[test]
fn an_undefined_service_is_an_error_not_a_skip() {
    let mut job: Job = serde_yaml::from_str("steps: [{ run: make }]").unwrap();
    job.services = vec!["postgres".into()];
    let config = CigenConfig {
        jobs: std::collections::BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    };
    let error = derive(&config, "test", std::path::Path::new("."))
        .expect_err("an undefined service must fail");
    assert!(
        error.to_string().contains("names service `postgres`"),
        "{error}"
    );
}

/// The `service:<name>` entry of `test`, whose top-level service `db` is `definition`.
fn service_entry(definition: &str) -> String {
    let mut job: Job = serde_yaml::from_str("steps: [{ run: make }]").unwrap();
    job.services = vec!["db".into()];
    let config = CigenConfig {
        services: serde_yaml::from_str(&format!("db:\n{definition}\n")).unwrap(),
        jobs: std::collections::BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    };
    let root = tempfile::tempdir().unwrap();
    git(root.path(), &["init", "-q"]);
    let derived = derive(&config, "test", root.path()).unwrap();
    let (_, json) = (derived.config.into_iter())
        .find(|(label, _)| label == "service:db")
        .expect("the service's entry");
    json
}

/// The whole definition is hashed, `entrypoint` and `command` included, with the version of how
/// providers render it: CircleCI dropped those two keys before #494, so a job that passed without
/// them reruns once rather than skipping with a command that never ran.
#[test]
fn a_services_entrypoint_command_and_rendering_are_in_its_entry() {
    let base = "  image: minio/minio\n  entrypoint: sh\n  command: [-c, 'minio server /data']";
    let entry = service_entry(base);
    // The exact entry, so bumping `SERVICE_RENDERING` (or dropping it) fails here, in the bytes
    // that are hashed, not only in a check of the constant.
    assert_eq!(
        entry,
        r#"{"definition":{"command":["-c","minio server /data"],"entrypoint":"sh","image":"minio/minio"},"rendering":2}"#,
        "bumped to 2 for #494"
    );
    assert_ne!(
        entry,
        service_entry(&base.replace("entrypoint: sh", "entrypoint: bash"))
    );
    assert_ne!(entry, service_entry(&base.replace("/data", "/other")));
    // A registry login still isn't: rotating it mustn't rerun the job.
    let login = format!("{base}\n  credentials: {{ username: u, password: p }}");
    assert_eq!(entry, service_entry(&login));
}

#[test]
fn words_split_on_shell_punctuation() {
    let found: Vec<&str> = words("FOO=1 ./bin/run --config=ci/a.yml; require('./x.js')").collect();
    assert_eq!(
        found,
        vec![
            "FOO",
            "1",
            "./bin/run",
            "--config",
            "ci/a.yml",
            "require",
            "./x.js"
        ]
    );
}

#[test]
fn paths_stay_inside_the_project() {
    assert_eq!(
        project_path("./scripts/a.sh").as_deref(),
        Some("scripts/a.sh")
    );
    assert_eq!(project_path("/etc/passwd"), None);
    assert_eq!(project_path("../outside"), None);
    assert_eq!(project_path("a/../../b"), None);
}

/// Actions from other repositories, a local composite action's included, are pinned by their
/// tag or branch; a full commit isn't; a `docker://` step is an image. Each action from another
/// repository also gets a pin for the image its files may name.
#[test]
fn remote_actions_and_docker_steps_become_floating_pins() {
    let root = tempfile::tempdir().unwrap();
    git(root.path(), &["init", "-q"]);
    let action = root.path().join("tools/setup");
    std::fs::create_dir_all(&action).unwrap();
    std::fs::write(
        action.join("action.yml"),
        "runs:\n  using: composite\n  steps:\n    - uses: acme/nested@main\n",
    )
    .unwrap();
    let commit = "1".repeat(40);
    let steps = format!(
        "steps:\n  - uses: actions/setup-node@v4\n  - uses: github/codeql-action/init@v3\n  \
         - uses: actions/checkout@{commit}\n  - uses: docker://alpine:3\n  - uses: ./tools/setup\n"
    );
    let plain: Job = serde_yaml::from_str("steps: [{ run: make }]").unwrap();
    let config = CigenConfig {
        jobs: std::collections::BTreeMap::from([
            ("test".to_string(), serde_yaml::from_str(&steps).unwrap()),
            ("plain".to_string(), plain),
        ]),
        ..Default::default()
    };
    let derived = derive(&config, "test", root.path()).unwrap();
    let pins: Vec<(&str, &str)> = derived
        .floating
        .iter()
        .map(|pin| (pin.toolchain.as_str(), pin.channel.as_str()))
        .collect();
    for expected in [
        ("action", "actions/setup-node@v4"),
        ("action", "github/codeql-action@v3"),
        ("action", "acme/nested@main"),
        ("image", "alpine:3"),
        ("action-images", "actions/setup-node@v4"),
        ("action-images", "github/codeql-action/init@v3"),
        ("action-images", &format!("actions/checkout@{commit}")),
    ] {
        assert!(pins.contains(&expected), "{expected:?} in {pins:?}");
    }
    // A full commit's ref needs no lookup; its files may still name an image (#851).
    assert!(
        !pins
            .iter()
            .any(|(toolchain, channel)| *toolchain == "action" && channel.contains(&commit)),
        "{pins:?}"
    );
    assert!(resolves_action_refs(&config, "test", root.path()));
    assert!(!resolves_action_refs(&config, "plain", root.path()));
    // A job cigen can't find is said to resolve refs: the plan's output is then only empty.
    assert!(resolves_action_refs(&config, "missing", root.path()));
}

/// Runs git in `dir`. Inside a git hook, an inherited `GIT_DIR` or `GIT_INDEX_FILE` would
/// point it at this repository instead.
fn git(dir: &std::path::Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    command.args(args).current_dir(dir);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    assert!(command.status().unwrap().success());
}

/// Steps in a `parallel:` group are steps like any other: a remote action's ref is pinned, and
/// a local action's files are hashed.
#[test]
fn steps_in_a_parallel_group_are_walked() {
    let root = tempfile::tempdir().unwrap();
    git(root.path(), &["init", "-q"]);
    let action = root.path().join("tools/setup");
    std::fs::create_dir_all(&action).unwrap();
    std::fs::write(
        action.join("action.yml"),
        "runs:\n  using: composite\n  steps:\n    - run: echo hi\n      shell: bash\n",
    )
    .unwrap();
    let job: Job = serde_yaml::from_str(
        "steps:\n  - parallel:\n      - uses: acme/x@v1\n      - uses: ./tools/setup\n",
    )
    .unwrap();
    let config = CigenConfig {
        jobs: std::collections::BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    };
    let derived = derive(&config, "test", root.path()).unwrap();
    assert!(
        derived
            .floating
            .iter()
            .any(|pin| pin.toolchain == "action" && pin.channel == "acme/x@v1"),
        "{:?}",
        derived.floating
    );
    assert!(
        derived
            .files
            .iter()
            .any(|file| file.starts_with("tools/setup")),
        "{:?}",
        derived.files
    );
}
