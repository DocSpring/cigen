use super::*;
use crate::schema::Step;

fn config(project: &Path, providers: &[&str]) -> CigenConfig {
    std::fs::write(project.join("Cargo.toml"), "").unwrap();
    std::fs::create_dir_all(project.join("tool")).unwrap();
    std::fs::write(project.join("tool/Cargo.toml"), "").unwrap();
    let job: Job = serde_yaml::from_str(
        "modules: [rust, { rust: { path: tool, cache: false } }]\nsteps:\n  - run: cargo test\n",
    )
    .unwrap();
    CigenConfig {
        providers: providers.iter().map(|p| p.to_string()).collect(),
        jobs: BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    }
}

fn label(step: &Step) -> String {
    match step {
        Step::Run(run) => run.run.command().lines().next().unwrap().to_string(),
        Step::RestoreCache { .. } => "restore".to_string(),
        Step::SaveCache { .. } => "save".to_string(),
        Step::Uses(uses) => uses.uses.split('@').next().unwrap().to_string(),
        Step::Custom(_) | Step::Modules { .. } => "custom".to_string(),
    }
}

#[test]
fn modules_wrap_the_job_steps_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(dir.path(), &["circleci"]);
    expand_jobs(&mut config, "circleci", dir.path()).unwrap();
    let job = &config.jobs["test"];
    let steps: Vec<String> = job.steps.iter().map(label).collect();
    assert_eq!(
        steps,
        [
            "cigen_rust_install() {",
            "restore",
            "[ -n \"${CARGO_INCREMENTAL+set}\" ] || echo 'export CARGO_INCREMENTAL=0' >> \"$BASH_ENV\"",
            "cd tool",
            "cargo test",
            "if [ -d target ]; then",
            "save",
        ]
    );
    assert_eq!(job.modules_digest.as_deref().map(str::len), Some(16));
    // Every step but the job's own `cargo test` is a module's, which the strict grammar skips.
    assert_eq!(job.module_steps, BTreeSet::from([0, 1, 2, 3, 5, 6]));
}

#[test]
fn the_hash_entries_hold_every_providers_expansion() {
    let dir = tempfile::tempdir().unwrap();
    let both = for_job(
        &config(dir.path(), &["circleci", "github"]),
        "test",
        dir.path(),
    )
    .unwrap();
    assert_eq!(both.entries.len(), 2);
    assert_eq!(both.entries[0].0, "module:0:rust");
    assert_eq!(both.entries[1].0, "module:1:rust");
    let entry = &both.entries[0].1;
    assert!(entry.contains("rustup toolchain install"), "{entry}");
    assert!(entry.contains("Swatinem/rust-cache@"), "{entry}");
    assert!(entry.contains("save_cache"), "{entry}");
    assert!(both.inputs.contains(&"tool/Cargo.lock".to_string()));

    // What a job runs for each provider is part of its hash.
    let github = for_job(&config(dir.path(), &["github"]), "test", dir.path()).unwrap();
    assert_ne!(github.digest, both.digest);
    assert_ne!(github.entries, both.entries);
}

/// The digest says whether regenerating would change the CI config: a version file the
/// steps read changes the hash entries, not the digest; a parameter that changes the steps
/// changes both.
#[test]
fn the_digest_covers_the_generated_steps_not_the_parameters() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("package.json"), "{}").unwrap();
    std::fs::write(dir.path().join(".nvmrc"), "22\n").unwrap();
    let node = |cache: bool| {
        let job: Job = serde_yaml::from_str(&format!(
            "modules: [{{ node: {{ package_manager: npm, install: false, cache: {cache} }} }}]\n\
             steps: [{{ run: npm test }}]\n"
        ))
        .unwrap();
        CigenConfig {
            providers: vec!["github".to_string()],
            jobs: BTreeMap::from([("test".to_string(), job)]),
            ..Default::default()
        }
    };
    let before = for_job(&node(false), "test", dir.path()).unwrap();
    std::fs::write(dir.path().join(".nvmrc"), "20\n").unwrap();
    let bumped = for_job(&node(false), "test", dir.path()).unwrap();
    assert_ne!(bumped.entries, before.entries);
    assert_eq!(bumped.digest, before.digest);

    std::fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
    let cached = for_job(&node(true), "test", dir.path()).unwrap();
    assert_ne!(cached.digest, bumped.digest);
}

#[test]
fn a_job_without_modules_adds_nothing() {
    let mut config = CigenConfig::default();
    config.jobs.insert(
        "plain".to_string(),
        serde_yaml::from_str("steps: [{ run: make }]").unwrap(),
    );
    let modules = for_job(&config, "plain", Path::new(".")).unwrap();
    assert_eq!(modules, JobModules::default());
}

#[test]
fn a_module_that_needs_another_must_come_after_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        "{\"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}",
    )
    .unwrap();
    std::fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
    std::fs::write(dir.path().join(".nvmrc"), "22\n").unwrap();
    for (modules, ok) in [
        ("[playwright]", false),
        ("[playwright, node]", false),
        ("[node, playwright]", true),
    ] {
        let job: Job = serde_yaml::from_str(&format!("modules: {modules}\nsteps: []\n")).unwrap();
        let config = CigenConfig {
            providers: vec!["github".to_string()],
            jobs: BTreeMap::from([("e2e".to_string(), job)]),
            ..Default::default()
        };
        let result = for_job(&config, "e2e", dir.path());
        if ok {
            result.unwrap();
        } else {
            let error = format!("{:#}", result.unwrap_err());
            assert!(
                error.contains("list `node` before it in the job's `modules:`"),
                "{modules}: {error}"
            );
        }
    }
}

/// A job with `steps`, using the rust module, on CircleCI.
fn placed(project: &Path, steps: &str) -> CigenConfig {
    std::fs::write(project.join("Cargo.toml"), "").unwrap();
    let job: Job = serde_yaml::from_str(&format!("modules: [rust]\nsteps:\n{steps}")).unwrap();
    CigenConfig {
        providers: vec!["circleci".to_string()],
        jobs: BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    }
}

#[test]
fn a_marker_puts_the_modules_steps_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = placed(
        dir.path(),
        "  - run: apt-get install -y libssl-dev\n  - modules: [rust]\n  - run: cargo test\n",
    );
    expand_jobs(&mut config, "circleci", dir.path()).unwrap();
    let steps: Vec<String> = config.jobs["test"].steps.iter().map(label).collect();
    assert_eq!(
        steps,
        [
            "apt-get install -y libssl-dev",
            "cigen_rust_install() {",
            "restore",
            "[ -n \"${CARGO_INCREMENTAL+set}\" ] || echo 'export CARGO_INCREMENTAL=0' >> \"$BASH_ENV\"",
            "cargo test",
            "if [ -d target ]; then",
            "save",
        ],
        "the steps it adds after the job's own stay at the end"
    );
    assert_eq!(
        config.jobs["test"].module_steps,
        BTreeSet::from([1, 2, 3, 5, 6])
    );
}

/// Moving a marker changes the generated config, so it changes the digest; a job with no
/// marker digests as it did before markers existed.
#[test]
fn the_digest_follows_the_marker() {
    let dir = tempfile::tempdir().unwrap();
    let digest = |steps: &str| {
        for_job(&placed(dir.path(), steps), "test", dir.path())
            .unwrap()
            .digest
    };
    let none = digest("  - run: a\n  - run: b\n");
    let after_a = digest("  - run: a\n  - modules: all\n  - run: b\n");
    let after_b = digest("  - run: a\n  - run: b\n  - modules: all\n");
    assert_ne!(none, after_a);
    assert_ne!(after_a, after_b);
    assert_eq!(
        none,
        digest("  - run: a\n  - run: c\n"),
        "own steps aren't in it"
    );
}
