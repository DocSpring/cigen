//! A job's placements (#863), the forms and their hashes: `generate` writes each placed form as a
//! job definition of its own, hashed as the job under the placement; a placed form's hash isn't
//! the job's, so a pass under one doesn't skip the other; and its hash takes in the job's own
//! `needs` as well as the form's.

mod support;

use support::fixture_repo::FixtureRepo;

/// `compile` builds `src/`; `test` needs it and reads `tests/`. Its `home` form runs on another
/// resource class, needs nothing, and waits for `compile` in a step instead.
const CONFIG: &str = "provider: circleci
placements:
  command: ./place-jobs
  force_default: force_default_form
workflows:
  ci:
    jobs:
      compile:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Compile, command: cat src/main.txt }
      test:
        image: cimg/base:current
        needs: [compile]
        inputs: ['tests/**']
        circleci: { resource_class: large, parallelism: 4 }
        steps:
          - run: { name: Test, command: cat tests/test.txt }
        placements:
          home:
            needs: []
            circleci: { resource_class: example/home-runner }
            steps:
              - run: { name: Wait For Compile, command: echo waiting }
              - run: { name: Test, command: cat tests/test.txt }
";

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/main.txt", "main\n")
        .write("tests/test.txt", "test\n")
        .write("place-jobs", "#!/bin/sh\necho test=home\n");
    repo
}

/// `cigen hash --job test` with `args`, as the job's hash step runs it.
fn hash(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .args(args)
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "{printed}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    printed
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn main_config(repo: &FixtureRepo) -> serde_yaml::Value {
    repo.generate();
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    serde_yaml::from_str(&text).unwrap()
}

/// The `run` command of the step of `job` in `main` named `name`.
fn step_command(main: &serde_yaml::Value, job: &str, name: &str) -> String {
    let steps = main["jobs"][job]["steps"].as_sequence().unwrap();
    steps
        .iter()
        .find_map(|step| {
            let run = step.get("run")?;
            (run.get("name")?.as_str()? == name)
                .then(|| run["command"].as_str().unwrap().to_string())
        })
        .unwrap_or_else(|| panic!("no step `{name}` in `{job}`: {steps:?}"))
}

/// The placed form is a job definition of its own, with the form's keys, hashed as `test` under
/// `home`. It has no workflow entry and the gate doesn't check it: it runs only in `test`'s place.
#[test]
fn a_placed_form_is_generated_as_its_own_job() {
    let main = main_config(&repo(CONFIG));
    let home = &main["jobs"]["test__home"];
    assert_eq!(home["resource_class"], "example/home-runner", "{home:?}");
    assert!(home.get("parallelism").is_none(), "{home:?}");
    assert_eq!(main["jobs"]["test"]["resource_class"], "large");
    let hash = step_command(&main, "test__home", "Hash inputs");
    assert!(hash.contains("cigen hash --job test "), "{hash}");
    assert!(hash.contains("--placement home"), "{hash}");
    // The default form (and its recorder, as it has `parallelism`) hashes as the job.
    for (name, job) in main["jobs"].as_mapping().unwrap() {
        let text = serde_yaml::to_string(job).unwrap();
        assert!(
            name.as_str() == Some("test__home") || !text.contains("--placement"),
            "{name:?}: {text}"
        );
    }
    step_command(&main, "test__home", "Wait For Compile");

    let entries = serde_yaml::to_string(&main["workflows"]).unwrap();
    assert!(!entries.contains("test__home"), "{entries}");
    let gate = serde_yaml::to_string(&main["jobs"]["cigen_gate"]).unwrap();
    assert!(!gate.contains("test__home"), "{gate}");
}

/// A pass under one placement never skips the job under another: the placed form's hash isn't
/// the default form's, so neither form's pass key matches the other's.
#[test]
fn a_placed_form_has_a_hash_of_its_own() {
    let repo = repo(CONFIG);
    repo.commit("initial");
    let default = hash(&repo, &[]);
    let home = hash(&repo, &["--placement", "home"]);
    assert_ne!(default, home);
    assert_eq!(home, hash(&repo, &["--placement", "home"]), "stable");
}

/// The placed form drops `compile` from its `needs`, but its hash still takes it in: a change
/// only `compile` sees reruns it.
#[test]
fn a_placed_forms_hash_takes_in_the_jobs_own_needs() {
    let repo = repo(CONFIG);
    repo.commit("initial");
    let before = hash(&repo, &["--placement", "home"]);
    repo.write("src/main.txt", "changed\n");
    repo.commit("change what compile reads");
    assert_ne!(before, hash(&repo, &["--placement", "home"]));

    // The form's own `needs` decide its `requires`, which the setup job uses when it runs it.
    let main = main_config(&repo);
    assert!(main["jobs"]["test__home"].get("requires").is_none());
}

/// The digest `generate` writes into the placed form's hash step is the one `cigen hash
/// --placement` computes, so the form isn't taken for a workflow older than its config.
#[test]
fn a_placed_forms_definition_digest_matches_its_hash() {
    let repo = repo(CONFIG);
    let main = main_config(&repo);
    repo.commit("initial");
    let command = step_command(&main, "test__home", "Hash inputs");
    let digest = command
        .split_whitespace()
        .skip_while(|word| *word != "--definition-digest")
        .nth(1)
        .expect("a definition digest")
        .to_string();
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test", "--placement", "home"])
        .args(["--definition-digest", &digest])
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{printed}");
    assert!(!printed.contains("regenerate"), "{printed}");
    assert_eq!(
        printed.lines().last().unwrap_or_default().trim(),
        hash(&repo, &["--placement", "home"])
    );
}

fn error(config: &str) -> String {
    let repo = repo(config);
    repo.try_generate().unwrap_err()
}

#[test]
fn what_a_placed_form_cant_do_is_refused() {
    for (from, to, message) in [
        (
            "placements:\n  command: ./place-jobs\n  force_default: force_default_form\n",
            "",
            "the config has no top-level `placements: { command }`",
        ),
        (
            "provider: circleci",
            "provider: [circleci, github]",
            "works on CircleCI only for now",
        ),
        ("          home:\n", "          ho__me:\n", "no `__`"),
        (
            "            needs: []\n",
            "            needs: [lint]\n",
            "has `lint` in its `needs`",
        ),
        (
            "        placements:\n          home:",
            "        matrix: { x: [a] }\n        placements:\n          home:",
            "which a job with `matrix` can't have yet",
        ),
        (
            "resource_class: example/home-runner }",
            "resource_class: example/home-runner, parallelism: 2 }",
            "runs in parallel, which a placed form can't do yet",
        ),
        (
            "            circleci: { resource_class: example/home-runner }\n",
            "",
            "runs in parallel, which a placed form can't do yet",
        ),
    ] {
        assert!(CONFIG.contains(from), "{from}");
        let error = error(&CONFIG.replacen(from, to, 1));
        assert!(error.contains(message), "{from} → {to}: {error}");
        assert!(
            error.contains("invalid_placement") || error.contains("error"),
            "{error}"
        );
    }
    let waiting = CONFIG.to_string()
        + "      watchdog:\n        image: cimg/base:current\n        when_placed: [away]\n        steps: [{ run: echo }]\n";
    let error = error(&waiting);
    assert!(
        error.contains("waits for placement `away`, but no job has a form under it"),
        "{error}"
    );
    let needed = CONFIG.replace(
        "        needs: [compile]\n",
        "        needs: [compile, watchdog]\n",
    ) + "      watchdog:\n        image: cimg/base:current\n        when_placed: [home]\n        steps: [{ run: echo }]\n";
    let refused = self::error(&needed);
    assert!(
        refused.contains("has `watchdog` in its `needs`, which runs only when a job is placed"),
        "{refused}"
    );
}

/// An `after_all` job doesn't wait for a `when_placed` job: it's left out of pipelines that place
/// nothing, so the wait would refuse the config (Ruby-style watchdogs sit beside approvals).
#[test]
fn after_all_leaves_out_when_placed_jobs() {
    let config = CONFIG.to_string()
        + "      watch:
        image: cimg/base:current
        when_placed: [home]
        needs: [compile]
        steps:
          - run: { name: Watch, command: echo watching }
      deploy:
        image: cimg/base:current
        after_all: true
        steps:
          - run: { name: Deploy, command: echo deploying }
";
    let main = main_config(&repo(&config));
    let entries = main["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    let requires = entries
        .iter()
        .find_map(|entry| entry.get("deploy"))
        .map(|entry| serde_yaml::to_string(&entry["requires"]).unwrap())
        .unwrap_or_default();
    assert!(requires.contains("test"), "{requires}");
    assert!(!requires.contains("watch"), "{requires}");
}

/// A `forced` form (#964) belongs to a `when_placed` job alone, which may have no other form, in
/// a config whose pipelines can be forced.
#[test]
fn a_forced_form_is_refused_where_it_cant_run() {
    let watchdog = "      watchdog:\n        image: cimg/base:current\n        when_placed: [home]\n        \
                    steps: [{ run: echo watching }]\n        placements:\n          forced:\n            \
                    steps: [{ run: echo nothing to watch }]\n";
    let with = CONFIG.to_string() + watchdog;
    repo(&with).generate();
    for (config, message) in [
        (
            with.replace("  force_default: force_default_form\n", ""),
            "needs `placements: { force_default }`",
        ),
        (
            CONFIG.replace("          home:\n", "          forced:\n"),
            "only a `when_placed` job has a `forced` form",
        ),
        (
            with.replace("          forced:\n", "          home:\n"),
            "can't also wait for one with `when_placed`",
        ),
        (
            with.replace("when_placed: [home]", "when_placed: [forced]"),
            "waits for placement `forced`, but no job has a form under it",
        ),
        (
            with.replace("provider: circleci", "provider: [circleci, github]"),
            "GitHub Actions has no `force_default`",
        ),
    ] {
        let error = error(&config);
        assert!(error.contains(message), "{message}: {error}");
    }
}
