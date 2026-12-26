//! Which edges the CircleCI setup job lets a need skip over (`--restores`), read from the
//! generated config. Only a job that takes a producer's outputs, over a direct `needs`, restores
//! them: a job further down never got them, so its edge holds the producer as before. And a
//! producer saves its outputs only after `Mark pass`, so a toolchain mismatch, which halts there,
//! saves none.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

fn generate(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/app.txt", "one\n");
    // The node module reads the project's package manager from these.
    for file in ["package.json", "pnpm-lock.yaml"] {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("integration_tests/module_node")
            .join(file);
        repo.write(file, &std::fs::read_to_string(fixture).unwrap());
    }
    repo.write(".nvmrc", "22\n");
    let output = support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    repo
}

/// The setup job's "Plan jobs" command, with the graph it reads written out as the flags of the
/// same names (`--after`, `--restores`): the plan reads them from `.circleci/graph.yml`.
fn plan_command(repo: &FixtureRepo) -> String {
    let command = plan_step(repo);
    let Ok(text) = std::fs::read_to_string(repo.path().join(".circleci/graph.yml")) else {
        assert!(!command.contains("--graph"), "{command}");
        return command;
    };
    assert!(
        command.contains(" --graph .circleci/graph.yml --graph-sha256 "),
        "{command}"
    );
    let graph: Value = serde_yaml::from_str(&text).unwrap();
    let mut flags = command;
    for (key, flag) in [("after", "after"), ("restores", "restores")] {
        for edge in graph[key].as_sequence().into_iter().flatten() {
            flags.push_str(&format!(" --{flag} {}", edge.as_str().unwrap()));
        }
    }
    flags
}

fn plan_step(repo: &FixtureRepo) -> String {
    let text = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    let config: Value = serde_yaml::from_str(&text).unwrap();
    config["jobs"]["setup"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find_map(|step| {
            let run = &step["run"];
            (run["name"].as_str() == Some("Plan jobs"))
                .then(|| run["command"].as_str().unwrap().to_string())
        })
        .expect("a Plan jobs step")
}

#[test]
fn only_a_direct_consumer_restores_its_producer() {
    let repo = generate(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        artifacts: [{path: dist}]\n        steps:\n          - run: mkdir -p dist && cp src/app.txt dist/\n      \
         test:\n        image: cimg/base:current\n        needs: [build]\n        inputs: ['tests/**']\n        steps:\n          - run: cat dist/app.txt\n      \
         deploy:\n        image: cimg/base:current\n        needs: [test]\n        inputs: ['deploy/**']\n        steps:\n          - run: echo deploy\n      \
         machine_test:\n        needs: [build]\n        inputs: ['tests/**']\n        circleci:\n          machine:\n            image: ubuntu-2204:current\n        steps:\n          - run: echo machine\n",
    );
    let command = plan_command(&repo);
    assert!(command.contains(" --restores test=build"), "{command}");
    assert!(!command.contains("deploy=build"), "{command}");
    assert!(!command.contains("--restores deploy="), "{command}");
    assert!(!command.contains("machine_test=build"), "{command}");
}

/// An approval job runs no steps, so it never restores: a `--restores` edge for it would make
/// the plan fail, and every job would run.
#[test]
fn an_approval_job_never_restores() {
    let repo = generate(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        artifacts: [{path: dist}]\n        steps:\n          - run: mkdir -p dist && cp src/app.txt dist/\n      \
         hold:\n        circleci: { type: approval }\n        needs: [build]\n      \
         test:\n        image: cimg/base:current\n        needs: [hold]\n        inputs: ['tests/**']\n        steps:\n          - run: echo hi\n",
    );
    let command = plan_command(&repo);
    assert!(!command.contains("--restores"), "{command}");
}

/// A job with modules records only when its toolchains match its hash: the save of its outputs
/// comes after that check, so a mismatch saves no outputs.
#[test]
fn a_toolchain_check_comes_before_the_outputs_are_saved() {
    let repo = generate(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/node:22.11.0\n        modules: [node]\n        inputs: ['src/**']\n        artifacts: [{path: dist}]\n        steps:\n          - run: mkdir -p dist && cp src/app.txt dist/\n",
    );
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let config: Value = serde_yaml::from_str(&text).unwrap();
    let steps = config["jobs"]["build"]["steps"].as_sequence().unwrap();
    let at = |find: &dyn Fn(&Value) -> bool| {
        steps
            .iter()
            .position(find)
            .unwrap_or_else(|| panic!("no such step in {text}"))
    };
    let check = at(&|step| {
        step["run"]["name"].as_str() == Some("Mark pass")
            && step["run"]["command"]
                .as_str()
                .is_some_and(|command| command.contains("cigen check-toolchains"))
    });
    let save = at(&|step| step["save_cache"]["name"].as_str() == Some("Save the job's outputs"));
    assert!(check < save, "{text}");
}
