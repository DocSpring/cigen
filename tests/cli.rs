mod support;

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::time::Duration;
use tempfile::tempdir;
use trycmd::TestCases;

#[test]
fn cli_coverage() {
    let cases = TestCases::new();
    // Ensure cigen resolves to compiled bin
    cases.register_bin("cigen", std::path::Path::new(env!("CARGO_BIN_EXE_cigen")));
    // Stable env
    cases.env("CIGEN_SKIP_CIRCLECI_CLI", "1");

    cases.env(
        "CIGEN_PLUGIN_DIR",
        support::plugin_dir().display().to_string(),
    );
    // Inside a git hook, an inherited GIT_DIR would point `cigen hash` at this repository.
    // trycmd can't unset a variable, so point it nowhere: git fails and patterns are matched
    // on the filesystem, as they are in the sandboxes, which aren't repositories.
    let no_git = support::repo_root().join("target/no-git-here");
    cases.env("GIT_DIR", no_git.display().to_string());
    // Run inside GitHub Actions, the cases mustn't see it: the checkout guard would find the
    // sandboxes aren't `GITHUB_SHA` (`cigen::checkout_guard`). trycmd can't unset it either.
    cases.env("GITHUB_ACTIONS", "");
    // Stand-in image digests, so no case asks a real registry.
    cases.env("CIGEN_IMAGE_DIGESTS", support::image_digests_url());
    cases.env("CIGEN_ACTION_REFS_FILE", support::action_refs_url());
    // Refresh the snapshots after an intended change with
    // `TRYCMD=overwrite cargo test --test cli -- cli_coverage`, and review the diff.
    cases.case("tests/cmd/*.trycmd");
}

#[test]
fn hash_subcommand_produces_deterministic_output() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("example.txt");
    std::fs::write(&file_path, "hello world")?;

    let mut cmd = support::cigen();
    cmd.current_dir(dir.path())
        .args(["hash", "-p", "example.txt"]);

    let output = cmd.assert().success().get_output().stdout.clone();
    let stdout = String::from_utf8(output)?;
    let produced = stdout.trim();

    // Outside a git work tree a file hashes by its bytes, under its own tag.
    let content = Sha256::digest(b"hello world");
    let mut file_hasher = Sha256::new();
    file_hasher.update(b"bytes\0");
    file_hasher.update(content);
    let file_digest = file_hasher.finalize();

    let mut aggregate = Sha256::new();
    aggregate.update(format!("hash-format {}\0", cigen::hashing::HASH_FORMAT).as_bytes());
    aggregate.update(b"example.txt");
    aggregate.update([0u8]);
    aggregate.update(file_digest);
    let expected = hex::encode(aggregate.finalize());

    assert_eq!(produced, expected);
    Ok(())
}

/// Waits out the hash cache's racy window (`RACY_WINDOW_NS`, a second), so the files just
/// written are kept.
fn settle() {
    std::thread::sleep(Duration::from_millis(1100));
}

/// The hash cache's key for `relative` in the checkout at `root`: its absolute path, so two
/// checkouts sharing a cache file keep their entries apart.
fn cache_key(root: &std::path::Path, relative: &str) -> String {
    fs::canonicalize(root)
        .unwrap()
        .join(relative)
        .to_string_lossy()
        .into_owned()
}

#[test]
fn hash_subcommand_persists_cache_entries() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let cache_path = dir.path().join(".cigen/cache/file-hashes.json");
    let file_path = dir.path().join("example.txt");
    fs::create_dir_all(dir.path().join(".cigen/cache"))?;
    fs::write(&file_path, "cached content")?;
    // A file changed within a second of the run isn't kept (racy, #394): let it settle.
    settle();

    let mut cmd = support::cigen();
    cmd.current_dir(dir.path()).args([
        "hash",
        "-p",
        "example.txt",
        "--cache",
        cache_path.to_str().unwrap(),
    ]);
    let first_hash = String::from_utf8(cmd.assert().success().get_output().stdout.clone())?;

    let cache_contents = fs::read_to_string(&cache_path)?;
    let file: Value = serde_json::from_str(&cache_contents)?;
    assert_eq!(file.get("version").and_then(Value::as_u64), Some(3));
    let cache = &file["entries"];
    let entry = cache
        .get(cache_key(dir.path(), "example.txt"))
        .ok_or("missing cache entry for example.txt")?;
    assert!(entry.get("hash").and_then(Value::as_str).is_some());
    assert!(entry.get("modified_ns").and_then(Value::as_str).is_some());
    assert!(entry.get("changed_ns").is_some());
    assert!(entry.get("inode").is_some());
    assert!(entry.get("size").is_some());

    // Subsequent run with the same metadata should hit the cache and keep the same hash.
    let mut second = support::cigen();
    second.current_dir(dir.path()).args([
        "hash",
        "-p",
        "example.txt",
        "--cache",
        cache_path.to_str().unwrap(),
    ]);
    let output = second.assert().success().get_output().stdout.clone();
    let second_hash = String::from_utf8(output)?;
    assert_eq!(second_hash.trim(), first_hash.trim());

    let cached_hash = entry
        .get("hash")
        .and_then(Value::as_str)
        .ok_or("missing cached hash")?;
    // Outside a git work tree: the file's bytes, under their tag.
    let mut file_hasher = Sha256::new();
    file_hasher.update(b"bytes\0");
    file_hasher.update(Sha256::digest(b"cached content"));
    assert_eq!(cached_hash, hex::encode(file_hasher.finalize()));

    Ok(())
}

#[test]
fn hash_subcommand_writes_github_output_when_requested() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("example.txt");
    fs::write(&file_path, "github output")?;
    let output_file = dir.path().join("output.txt");

    let mut cmd = support::cigen();
    cmd.current_dir(dir.path())
        .args(["hash", "-p", "example.txt", "--output", "job_hash"]);
    cmd.env("GITHUB_OUTPUT", &output_file);
    cmd.assert().success();

    let contents = fs::read_to_string(&output_file)?;
    assert!(contents.contains("job_hash="));
    Ok(())
}

#[test]
fn hash_job_mode_reflects_config_and_source_changes() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let repo = dir.path();

    let git = |args: &[&str]| -> Result<(), Box<dyn std::error::Error>> {
        let status = cigen_mockci::git::command()
            .args(args)
            .current_dir(repo)
            .status()?;
        assert!(status.success(), "git {:?} failed", args);
        Ok(())
    };

    // Initialize git repository to satisfy git ls-files lookups.
    git(&["init"])?;
    git(&["config", "user.email", "ci@example.com"])?;
    git(&["config", "user.name", "CI Agent"])?;

    // Write minimal project contents.
    fs::create_dir_all(repo.join("src"))?;
    fs::create_dir_all(repo.join(".cigen/workflows/ci/jobs"))?;

    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )?;
    fs::write(repo.join("src/lib.rs"), "pub fn value() -> u8 { 1 }\n")?;

    fs::write(
        repo.join(".cigen/config.yml"),
        "provider: github\ninput_groups:\n  rust:\n    - \"src/**/*.rs\"\n    - \"Cargo.toml\"\n",
    )?;

    fs::write(
        repo.join(".cigen/workflows/ci/jobs/fmt.yml"),
        "image: rust:latest\ninputs:\n  - \"@rust\"\nsteps:\n  - run:\n      name: Format\n      command: cargo fmt -- --check\n",
    )?;

    git(&["add", "."])?;
    let status = cigen_mockci::git::command()
        .args(["commit", "-m", "initial"])
        .env("GIT_AUTHOR_NAME", "CI Agent")
        .env("GIT_AUTHOR_EMAIL", "ci@example.com")
        .env("GIT_COMMITTER_NAME", "CI Agent")
        .env("GIT_COMMITTER_EMAIL", "ci@example.com")
        .current_dir(repo)
        .status()?;
    assert!(status.success(), "initial commit failed");
    settle();

    let mut cmd = support::cigen();
    cmd.current_dir(repo).args([
        "hash",
        "--job",
        "fmt",
        "--config",
        ".cigen",
        "--cache",
        ".cigen/cache/file-hashes.json",
    ]);
    let digest_one = String::from_utf8(cmd.assert().success().get_output().stdout.clone())?;

    let cache_contents = fs::read_to_string(repo.join(".cigen/cache/file-hashes.json"))?;
    let file: Value = serde_json::from_str(&cache_contents)?;
    assert_eq!(file.get("version").and_then(Value::as_u64), Some(3));
    let cache = &file["entries"];
    assert!(cache.get(cache_key(repo, "Cargo.toml")).is_some());
    assert!(cache.get(cache_key(repo, "src/lib.rs")).is_some());

    // Modify tracked source file; the hash should change on the next run.
    std::thread::sleep(Duration::from_secs(1));
    fs::write(repo.join("src/lib.rs"), "pub fn value() -> u8 { 2 }\n")?;

    let mut second = support::cigen();
    second.current_dir(repo).args([
        "hash",
        "--job",
        "fmt",
        "--config",
        ".cigen",
        "--cache",
        ".cigen/cache/file-hashes.json",
    ]);
    let digest_two = String::from_utf8(second.assert().success().get_output().stdout.clone())?;

    assert_ne!(digest_one.trim(), digest_two.trim());
    Ok(())
}

#[test]
fn generate_fails_when_no_provider_is_configured() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("cigen.yml"),
        "workflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        steps:\n          - run: cargo test\n",
    )?;
    let output = tempdir()?;

    let assert = support::cigen()
        .current_dir(dir.path())
        .args(["generate", "--config", "cigen.yml", "--output"])
        .arg(output.path())
        .assert()
        .failure();
    let stderr = String::from_utf8(assert.get_output().stderr.clone())?;
    assert!(stderr.contains("no CI provider configured"), "{stderr}");
    assert_eq!(
        fs::read_dir(output.path())?.count(),
        0,
        "nothing is written"
    );
    Ok(())
}

#[test]
fn generate_writes_into_the_configs_project_from_any_directory()
-> Result<(), Box<dyn std::error::Error>> {
    let project = tempdir()?;
    let elsewhere = tempdir()?;
    fs::create_dir_all(project.path().join(".cigen/workflows/ci/jobs"))?;
    fs::write(
        project.path().join(".cigen/config.yml"),
        "provider: github\n",
    )?;
    fs::write(
        project.path().join(".cigen/workflows/ci/jobs/test.yml"),
        "image: rust:latest\nsteps:\n  - run:\n      name: Test\n      command: cargo test\n",
    )?;

    support::cigen()
        .current_dir(elsewhere.path())
        .args(["generate", "--config"])
        .arg(project.path().join(".cigen"))
        .assert()
        .success();

    assert!(project.path().join(".github/workflows/ci.yml").is_file());
    assert!(!elsewhere.path().join(".github").exists());
    Ok(())
}
