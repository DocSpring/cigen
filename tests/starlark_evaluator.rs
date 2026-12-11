//! #648: cigen runs `cigen-starlark` on the `.star` files of a `.cigen/` config. These tests
//! drive the protocol through the real binary: what comes back, what the evaluator may read
//! (the config's `.star` files and the project's tracked files, all through cigen), and how a
//! missing or mismatched evaluator fails.

mod support;

use cigen::config::starlark::{Evaluation, Registration, evaluate_with, evaluate_within};
use cigen::config::{ConfigError, ErrorCode};
use std::path::{Path, PathBuf};
use support::fixture_repo::FixtureRepo;

fn binary() -> PathBuf {
    support::plugin_dir().join(cigen::plugin::starlark_binary())
}

fn evaluation(repo: &FixtureRepo) -> Result<Evaluation, ConfigError> {
    evaluate_with(&repo.path().join(".cigen"), &binary())
}

fn evaluate(repo: &FixtureRepo) -> Result<Vec<Registration>, ConfigError> {
    evaluation(repo).map(|evaluation| evaluation.registrations)
}

fn failure(repo: &FixtureRepo) -> ConfigError {
    let error = evaluate(repo).unwrap_err();
    assert_eq!(error.code, ErrorCode::StarlarkError, "{error}");
    error
}

fn yaml(text: &str) -> serde_yaml::Value {
    serde_yaml::from_str(text).unwrap()
}

/// An invented project: a test suite split into shards.
fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write("suite/shards.txt", "unit\nfeature\n")
        .write(".gitignore", "build/\n");
    repo
}

#[test]
fn entries_and_their_helpers_register_config() {
    let repo = project();
    repo.write(
        ".cigen/shards.star",
        r#"
load("//lib/suite.star", "shard_job")
for name in repo.read("suite/shards.txt").splitlines():
    shard_job(name)
cigen.workflow("ci", on = {"push": None})
"#,
    )
    .write(
        ".cigen/lib/suite.star",
        r#"
def shard_job(name, retries = 2):
    cigen.job("ci", "test/" + name, image = "node:latest", retries = retries,
              steps = [{"run": "npm test -- " + name}])
"#,
    )
    .write(
        ".cigen/lint.star",
        r#"cigen.command("lint", run = "npm run lint")"#,
    );
    repo.commit("star");
    let dir = repo.path().join(".cigen");
    let registrations = evaluate(&repo).unwrap();
    let paths: Vec<String> = registrations.iter().map(|r| r.path.join(".")).collect();
    assert_eq!(
        paths,
        [
            "commands.lint",
            "workflows.ci.jobs.test/unit",
            "workflows.ci.jobs.test/feature",
            "workflows.ci"
        ]
    );
    let unit = &registrations[1];
    assert_eq!(
        unit.value,
        yaml("image: node:latest\nretries: 2\nsteps:\n  - run: npm test -- unit\n")
    );
    // An int comes back as a number, not text.
    assert!(unit.value["retries"].is_u64());
    // Where it was made: the helper's call to `cigen.job`.
    assert_eq!(unit.file, dir.join("lib/suite.star"));
    assert_eq!(unit.line, Some(3));
    assert_eq!(registrations[0].file, dir.join("lint.star"));
}

#[test]
fn a_config_without_star_files_needs_no_evaluator() {
    let repo = project();
    let evaluation = evaluate_with(&repo.path().join(".cigen"), Path::new("/nonexistent")).unwrap();
    assert_eq!(evaluation, Evaluation::default());
}

#[test]
fn star_files_without_the_evaluator_fail_loudly() {
    let repo = project();
    repo.write(".cigen/jobs.star", "");
    let missing = repo
        .path()
        .join("bin")
        .join(cigen::plugin::starlark_binary());
    let error = evaluate_with(&repo.path().join(".cigen"), &missing).unwrap_err();
    assert_eq!(error.code, ErrorCode::StarlarkError);
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
    assert!(
        error.message.contains(&missing.display().to_string()),
        "{error}"
    );
    assert!(error.suggestion.unwrap().contains("install.sh"));
}

/// The evaluator speaks first; cigen refuses any version but its own before sending anything.
#[cfg(unix)]
#[test]
fn an_evaluator_of_another_version_is_refused() {
    let repo = project();
    repo.write(".cigen/jobs.star", "");
    let fake = program(
        &repo,
        "#!/bin/sh\necho '{\"hello\":{\"protocol\":1,\"version\":\"0.0.1\"}}'\ncat >/dev/null\n",
    );
    let error = evaluate_with(&repo.path().join(".cigen"), &fake).unwrap_err();
    assert_eq!(error.code, ErrorCode::StarlarkError);
    let ours = env!("CARGO_PKG_VERSION");
    assert!(
        error
            .message
            .contains(&format!("cigen-starlark 0.0.1, and this is cigen {ours}")),
        "{error}"
    );
    assert!(error.suggestion.unwrap().contains("Reinstall"));
}

/// `repo.*` sees what git tracks: an untracked or ignored file that matches changes nothing.
#[test]
fn repo_sees_only_tracked_files() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        r#"
cigen.command("files", run = " ".join(repo.glob("suite/**")),
              exists = [repo.exists("suite/shards.txt"), repo.exists("suite/local.txt")])
"#,
    );
    repo.commit("star");
    let before = evaluate(&repo).unwrap();
    repo.write("suite/local.txt", "browser\n")
        .write("build/suite/out.txt", "");
    assert_eq!(evaluate(&repo).unwrap(), before);
    assert_eq!(
        before[0].value,
        yaml("exists: [true, false]\nrun: suite/shards.txt\n")
    );

    repo.write(".cigen/jobs.star", r#"repo.read("suite/local.txt")"#);
    let error = failure(&repo);
    assert!(error.message.contains("git doesn't track it"), "{error}");
}

#[test]
fn yaml_decode_reads_yaml_as_config_files_are_read() {
    let repo = project();
    repo.write("suite/defaults.yml", "image: node:latest\nretries: 3\n")
        .write(
            ".cigen/jobs.star",
            r#"
defaults = yaml.decode(repo.read("suite/defaults.yml"))
cigen.template("suite", retries = defaults["retries"], image = defaults["image"])
"#,
        );
    repo.commit("star");
    assert_eq!(
        evaluate(&repo).unwrap()[0].value,
        yaml("image: node:latest\nretries: 3\n")
    );
}

#[test]
fn a_float_is_refused_at_its_key() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        r#"cigen.job("ci", "test", parallelism = 1.5)"#,
    );
    let error = failure(&repo);
    assert!(
        error
            .message
            .contains("`workflows.ci.jobs.test.parallelism` is the float 1.5"),
        "{error}"
    );
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
    assert_eq!(error.line.map(|line| line.get()), Some(1));
}

#[test]
fn a_load_cycle_is_an_error_naming_it() {
    let repo = project();
    repo.write(".cigen/jobs.star", r#"load("//lib/a.star", "a")"#)
        .write(".cigen/lib/a.star", "load(\"b.star\", \"b\")\na = 1\n")
        .write(".cigen/lib/b.star", "load(\"a.star\", \"a\")\nb = 1\n");
    let error = failure(&repo);
    assert!(
        error.message.contains(
            "these files load each other in a cycle: lib/a.star -> lib/b.star -> lib/a.star"
        ),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_load_through_a_link_is_refused() {
    let repo = project();
    repo.write(".cigen/jobs.star", r#"load("//shared/a.star", "a")"#)
        .write("shared/a.star", "a = 1\n");
    std::os::unix::fs::symlink(
        repo.path().join("shared"),
        repo.path().join(".cigen/shared"),
    )
    .unwrap();
    let error = failure(&repo);
    assert!(error.message.contains("goes through the link"), "{error}");
}

#[test]
fn a_loop_past_the_tick_budget_says_what_to_look_for() {
    let repo = project();
    repo.write(".cigen/jobs.star", "for i in range(100000000):\n    pass\n");
    let error = failure(&repo);
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
    assert!(
        error.suggestion.unwrap().contains("1000000 ticks"),
        "{}",
        error.message
    );

    // In a helper's top level, the error is the helper's.
    repo.write(".cigen/jobs.star", r#"load("//lib/slow.star", "x")"#)
        .write(
            ".cigen/lib/slow.star",
            "x = 0\nfor i in range(100000000):\n    pass\n",
        );
    let error = failure(&repo);
    assert_eq!(error.file, Some(repo.path().join(".cigen/lib/slow.star")));

    // In a helper's function called from an entry, the error names the function and its file.
    repo.write(
        ".cigen/jobs.star",
        "load(\"//lib/slow.star\", \"spin\")\nspin()\n",
    )
    .write(
        ".cigen/lib/slow.star",
        "def spin():\n    for i in range(100000000):\n        pass\n",
    );
    let error = failure(&repo);
    assert!(error.message.ends_with(", in `spin`"), "{error}");
    assert_eq!(error.file, Some(repo.path().join(".cigen/lib/slow.star")));
    assert_eq!(
        error.line.map(|line| line.get()),
        Some(2),
        "the loop: {error}"
    );

    // An error with a line in a helper's top level is at that line, not at the `load()`.
    repo.write(".cigen/lib/slow.star", "x = 0\nfail(\"no shards\")\n");
    let error = failure(&repo);
    assert_eq!(error.file, Some(repo.path().join(".cigen/lib/slow.star")));
    assert_eq!(error.line.map(|line| line.get()), Some(2), "{error}");
}

/// `print` goes to stderr, outside the protocol on stdout.
#[test]
fn print_leaves_the_protocol_alone() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        "print('{\"done\": {}}')\ncigen.command(\"a\", run = \"true\")\n",
    );
    assert_eq!(evaluate(&repo).unwrap().len(), 1);
}

/// The keys of the mapping `value`, in order.
fn keys(value: &serde_yaml::Value) -> Vec<&str> {
    value
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect()
}

/// A dict's keys reach the config in the order they were written, as a YAML file's do, and so
/// do `yaml.decode`'s and a call's keyword arguments.
#[test]
fn keys_stay_in_the_order_they_were_written() {
    let repo = project();
    repo.write("suite/env.yml", "ZEBRA: 1\nAPPLE: 2\nMANGO: 3\n")
        .write(
            ".cigen/jobs.star",
            r#"
cigen.job("ci", "test", steps = [{"run": "true"}], image = "node:latest",
          env = {"Z": "1", "A": "2", "M": "3"},
          variables = yaml.decode(repo.read("suite/env.yml")))
"#,
        );
    repo.commit("star");
    let job = &evaluate(&repo).unwrap()[0].value;
    assert_eq!(keys(job), ["steps", "image", "env", "variables"]);
    assert_eq!(keys(&job["env"]), ["Z", "A", "M"]);
    assert_eq!(keys(&job["variables"]), ["ZEBRA", "APPLE", "MANGO"]);
}

/// cigen records what the config was built from: every `.star` file and every answer.
#[test]
fn every_read_is_recorded() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        r#"
load("//lib/x.star", "x")
cigen.command("a", run = repo.read("suite/shards.txt"),
              found = [repo.exists("suite/none.txt")], files = repo.glob("suite/*"))
# The same file and path named another way are recorded once, as above.
cigen.command("b", run = repo.read("./suite/../suite/shards.txt"),
              found = [repo.exists("./suite/none.txt")])
"#,
    )
    .write(".cigen/lib/x.star", "x = 1\n");
    repo.commit("star");
    let reads = evaluation(&repo).unwrap().reads;
    let sha = |text: &str| {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(text.as_bytes()))
    };
    assert_eq!(
        reads.star_files.keys().collect::<Vec<_>>(),
        ["jobs.star", "lib/x.star"]
    );
    assert_eq!(reads.star_files["lib/x.star"], sha("x = 1\n"));
    assert_eq!(reads.files.keys().collect::<Vec<_>>(), ["suite/shards.txt"]);
    assert_eq!(reads.files["suite/shards.txt"], sha("unit\nfeature\n"));
    assert_eq!(reads.exists.keys().collect::<Vec<_>>(), ["suite/none.txt"]);
    assert!(!reads.exists["suite/none.txt"]);
    assert_eq!(reads.globs["suite/*"], ["suite/shards.txt"]);
}

/// A value nested past the limit is an error at its key, well before the pipe's JSON limit.
#[test]
fn a_value_nested_too_deep_is_refused_at_its_key() {
    // `lists` lists, one inside the next.
    let nested = |lists: usize| {
        format!(
            "v = []\nfor i in range({}):\n    v = [v]\ncigen.command(\"a\", run = \"true\", deep = v)\n",
            lists - 1
        )
    };
    let repo = project();
    repo.write(".cigen/jobs.star", &nested(64));
    assert_eq!(evaluate(&repo).unwrap().len(), 1, "64 deep is the limit");

    repo.write(".cigen/jobs.star", &nested(65));
    let error = failure(&repo);
    // The 65th list is the one refused, at the key it's under.
    let at = format!("`commands.a.deep{}`", "[0]".repeat(64));
    assert!(
        error.message.contains(&at) && error.message.contains("more than 64 deep"),
        "{error}"
    );
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
}

/// Config files refuse a key that isn't a string; `yaml.decode` refuses it the same way, at any
/// depth, rather than turning it into a string on the way to the evaluator.
#[test]
fn yaml_decode_refuses_keys_that_are_not_strings_as_config_files_do() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        r#"yaml.decode(repo.read("suite/keys.yml"))"#,
    );
    for (yaml, key) in [
        ("1: unit\n", "Number(1)"),
        ("env:\n  true: x\n", "Bool(true)"),
        ("shards:\n  - 1.5: feature\n", "Number(1.5)"),
    ] {
        repo.write("suite/keys.yml", yaml);
        repo.commit(yaml);
        let error = failure(&repo);
        assert!(
            error
                .message
                .contains(&format!("config keys must be strings, found {key}")),
            "{yaml}: {error}"
        );
    }

    // Quoted, they're strings and read.
    repo.write("suite/keys.yml", "\"1\": unit\nenv:\n  \"true\": x\n");
    repo.commit("quoted");
    assert!(evaluate(&repo).is_ok());
}

#[test]
fn yaml_decode_refuses_duplicate_keys_as_config_files_do() {
    let repo = project();
    repo.write("suite/dup.yml", "image: a\nimage: b\n").write(
        ".cigen/jobs.star",
        r#"yaml.decode(repo.read("suite/dup.yml"))"#,
    );
    repo.commit("star");
    let error = failure(&repo);
    assert!(error.message.contains("image"), "{error}");
}

/// `repo.glob` refuses what `repo.read` refuses: an absolute pattern, and links.
#[cfg(unix)]
#[test]
fn glob_lists_only_what_read_reads() {
    let repo = project();
    std::os::unix::fs::symlink("shards.txt", repo.path().join("suite/link.txt")).unwrap();
    repo.write(
        ".cigen/jobs.star",
        r#"cigen.command("a", run = " ".join(repo.glob("suite/**")))"#,
    );
    repo.commit("star");
    assert_eq!(
        evaluate(&repo).unwrap()[0].value,
        yaml("run: suite/shards.txt\n")
    );

    repo.write(".cigen/jobs.star", r#"repo.glob("/etc/*")"#);
    let error = failure(&repo);
    assert!(error.message.contains("is absolute"), "{error}");
}

#[cfg(unix)]
#[test]
fn an_entry_that_is_a_link_is_refused_as_one() {
    let repo = project();
    repo.write("shared/jobs.star", "");
    std::os::unix::fs::symlink(
        repo.path().join("shared/jobs.star"),
        repo.path().join(".cigen/jobs.star"),
    )
    .unwrap();
    let error = failure(&repo);
    assert!(error.message.contains("entry is a link"), "{error}");
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
}

/// A stand-in evaluator: a shell script that says `hello` as cigen `ours` would, then runs
/// `then`.
#[cfg(unix)]
fn fake(repo: &FixtureRepo, protocol: u32, then: &str) -> PathBuf {
    repo.write(".cigen/jobs.star", "");
    program(
        repo,
        &format!(
            "#!/bin/sh\necho '{{\"hello\":{{\"protocol\":{protocol},\"version\":\"{}\"}}}}'\n{then}\n",
            env!("CARGO_PKG_VERSION")
        ),
    )
}

/// `script` as an executable `cigen-starlark` in the repo. `cp` writes it, not this process:
/// a handle open for writing here could pass to another test's fork, and running the program
/// would fail with "Text file busy" until that child execs.
#[cfg(unix)]
fn program(repo: &FixtureRepo, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let source = repo.path().join("cigen-starlark.sh");
    std::fs::write(&source, script).unwrap();
    let program = repo.path().join("cigen-starlark");
    let copied = std::process::Command::new("cp")
        .arg(&source)
        .arg(&program)
        .status()
        .unwrap();
    assert!(copied.success());
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[cfg(unix)]
#[test]
fn another_protocol_is_refused_by_number() {
    let repo = project();
    let fake = fake(&repo, 99, "cat >/dev/null");
    let error = evaluate_with(&repo.path().join(".cigen"), &fake).unwrap_err();
    assert!(
        error.message.contains("speaking protocol 99")
            && error.message.contains("speaks protocol 1"),
        "{error}"
    );
}

/// The evaluator starts with an empty environment: cigen's may hold secrets.
#[cfg(unix)]
#[test]
fn the_evaluator_gets_no_environment() {
    let repo = project();
    let fake = fake(
        &repo,
        1,
        r#"read line
printf '{"failed":{"message":"%s"}}\n' "$(env | cut -d= -f1 | tr '\n' ' ')""#,
    );
    let error = evaluate_with(&repo.path().join(".cigen"), &fake).unwrap_err();
    assert!(
        !error.message.contains("HOME") && !error.message.contains("CARGO"),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn an_evaluator_that_stops_answering_is_stopped() {
    let repo = project();
    let fake = fake(&repo, 1, "sleep 30");
    let started = std::time::Instant::now();
    let error = evaluate_within(
        &repo.path().join(".cigen"),
        &fake,
        std::time::Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(started.elapsed().as_secs() < 10);
    assert!(
        error.message.contains("sent nothing for 1 seconds"),
        "{error}"
    );
}

/// What an evaluator registers comes from the config's `.star` files, never elsewhere.
#[cfg(unix)]
#[test]
fn a_registration_from_outside_the_config_is_refused() {
    let repo = project();
    let fake = fake(
        &repo,
        1,
        r#"read line
echo '{"done":{"registrations":[{"path":["commands","a"],"value":{},"file":"../../etc/x.star","line":1}],"ticks":0}}'"#,
    );
    let error = evaluate_with(&repo.path().join(".cigen"), &fake).unwrap_err();
    assert!(error.message.contains("from outside the config"), "{error}");
}
