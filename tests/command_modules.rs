//! A command whose steps hold `- modules:` (#436) is put into each job that uses it, its
//! parameters filled in, so the job's modules go where the command says: a shared setup of "delete
//! two folders, install, build" is one command. The job is hashed as it runs: a change to the
//! command's steps, to a value the job gives it, or to a module's files moves its hash.

mod support;

use support::fixture_repo::FixtureRepo;

const COMMANDS: &str = "commands:
  setup:
    parameters:
      drop: { type: string }
      target: { type: string, default: build }
    steps:
      - run: rm -rf << parameters.drop >>
      - modules: all
      - run: make << parameters.target >>
  lint:
    steps:
      - run: make lint
";

fn config(provider: &str, call: &str, modules: bool) -> String {
    let modules = if modules {
        "        modules: [{ rust: { toolchain: '1.85.0' } }]\n"
    } else {
        ""
    };
    format!(
        "provider: {provider}
{COMMANDS}workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
{modules}        inputs: ['src/**']
        steps:
          - {call}
          - lint
"
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "pub fn f() {}\n")
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("Cargo.lock", "# lock\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap()
}

fn said(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn hash(repo: &FixtureRepo) -> String {
    let output = run(repo, &["hash", "--job", "build"]);
    assert!(output.status.success(), "{}", said(&output));
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .last()
        .unwrap()
        .to_string()
}

/// The command's steps are in the job, filled in, with the modules' steps where it places them.
#[test]
fn a_command_places_the_jobs_modules() {
    for provider in ["github", "circleci"] {
        let repo = repo(&config(provider, "setup: { drop: examples }", true));
        let output = run(&repo, &["generate"]);
        assert!(output.status.success(), "{provider}: {}", said(&output));
        let path = if provider == "github" {
            ".github/workflows/ci.yml"
        } else {
            ".circleci/main.yml"
        };
        let text = std::fs::read_to_string(repo.path().join(path)).unwrap();
        let drop = text
            .find("rm -rf examples")
            .expect("the command's first step, filled in");
        let build = text
            .find("make build")
            .expect("its last step, with the default");
        let toolchain = text.find("1.85.0").expect("the rust module's steps");
        assert!(drop < toolchain && toolchain < build, "{provider}: {text}");
        if provider == "circleci" {
            // The command with modules isn't a CircleCI command; one without stays one.
            let config: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
            let commands = &config["commands"];
            assert!(commands.get("setup").is_none(), "{text}");
            assert!(commands.get("lint").is_some(), "{text}");
        }
    }
}

#[test]
fn the_command_and_its_values_and_the_modules_files_are_hashed() {
    let repo = repo(&config("github", "setup: { drop: examples }", true));
    let first = hash(&repo);
    // A step inside the command.
    repo.write(
        "cigen.yml",
        &config("github", "setup: { drop: examples }", true).replace(
            "make << parameters.target >>",
            "make -j2 << parameters.target >>",
        ),
    );
    repo.commit("command step");
    let second = hash(&repo);
    assert_ne!(first, second, "a step of the command");
    // A value the job gives it.
    repo.write(
        "cigen.yml",
        &config("github", "setup: { drop: fixtures }", true).replace(
            "make << parameters.target >>",
            "make -j2 << parameters.target >>",
        ),
    );
    repo.commit("parameter value");
    let third = hash(&repo);
    assert_ne!(second, third, "a parameter's value");
    // A module's files.
    repo.write("Cargo.lock", "# lock 2\n");
    repo.commit("lockfile");
    assert_ne!(third, hash(&repo), "the rust module's lockfile");
}

/// A job with no modules that uses the command is refused, as a job's own `- modules:` step
/// is, naming the command and the job.
#[test]
fn a_job_without_modules_is_refused() {
    let repo = repo(&config("github", "setup: { drop: examples }", false));
    let output = run(&repo, &["validate"]);
    assert!(!output.status.success());
    assert!(
        said(&output).contains(
            "job `build` uses command `setup`, which has a `- modules:` step, but lists no modules"
        ),
        "{}",
        said(&output)
    );
}

/// The call's parameters are checked before the command is put in: one it doesn't declare, and
/// a required one left out.
#[test]
fn the_parameters_are_checked_first() {
    for (call, expected) in [
        (
            "setup: { drop: x, extra: y }",
            "job `build` uses command `setup`: it has no parameter `extra` (it declares: drop, target)",
        ),
        (
            "setup",
            "job `build` uses command `setup`: it needs a value for parameter `drop`, which has no default",
        ),
    ] {
        let repo = repo(&config("github", call, true));
        for command in ["validate", "generate"] {
            let output = run(&repo, &[command]);
            assert!(!output.status.success(), "{call} {command}");
            assert!(
                said(&output).contains(expected),
                "{call} {command}: {}",
                said(&output)
            );
        }
    }
}

/// Another command can't use one with `- modules:`: only a job knows which modules to place.
#[test]
fn a_command_using_one_with_modules_is_refused() {
    let config = config("github", "outer", true).replace(
        "  lint:\n",
        "  outer:\n    steps:\n      - setup: { drop: x }\n  lint:\n",
    );
    let repo = repo(&config);
    let output = run(&repo, &["validate"]);
    assert!(!output.status.success());
    assert!(
        said(&output)
            .contains("command `outer` uses command `setup`, which has a `- modules:` step"),
        "{}",
        said(&output)
    );
}

/// A value that's a whole template keeps its type: `continue-on-error: << parameters.soft >>`
/// gets the boolean, not the text `'true'`, which GitHub refuses.
#[test]
fn a_whole_template_keeps_its_type() {
    let config = config("github", "checks", true).replace(
        "  lint:\n",
        "  checks:\n    parameters:\n      soft: { type: boolean, default: true }\n    steps:\n      - modules: all\n      - run: make check\n        continue-on-error: << parameters.soft >>\n  lint:\n",
    );
    let repo = repo(&config);
    let output = run(&repo, &["generate"]);
    assert!(output.status.success(), "{}", said(&output));
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["build"]["steps"].as_sequence().unwrap();
    let check = steps
        .iter()
        .find(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains("make check"))
        })
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(
        check["continue-on-error"],
        serde_yaml::Value::Bool(true),
        "{text}"
    );
}
