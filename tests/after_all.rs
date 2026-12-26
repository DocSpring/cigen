//! `after_all`: a job that waits for every other job in its workflow, minus `gates: false` jobs,
//! CircleCI approvals, other `after_all` jobs and the jobs that wait for it. Loading resolves it
//! into `after`, so generation, `cigen plan` and the hash treat the added jobs as written there.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

/// A workflow as a deploying project writes it: CI jobs (`unit` a matrix), a notice that only
/// reports, an approval and a deploy that each wait for every CI job, and a smoke test after the
/// deploy. `extra` goes at the end of the jobs.
fn cigen_yml(provider: &str, approval: bool, extra: &str) -> String {
    let hold = if approval {
        "      hold:\n        circleci: { type: approval }\n        after_all: true\n"
    } else {
        ""
    };
    let deploy_needs = if approval {
        "        needs: [hold]\n"
    } else {
        ""
    };
    format!(
        "provider: {provider}\nworkflows:\n  ci:\n    jobs:\n      \
         lint:\n        image: cimg/base:current\n        inputs: ['lint/**']\n        steps: [{{ run: ./lint }}]\n      \
         unit:\n        image: cimg/base:current\n        matrix:\n          n: ['1', '2']\n        \
         steps: [{{ run: './unit ${{{{ matrix.n }}}}' }}]\n      \
         e2e:\n        image: cimg/base:current\n        needs: [unit]\n        steps: [{{ run: ./e2e }}]\n      \
         notify:\n        image: cimg/base:current\n        gates: false\n        after: [e2e]\n        \
         steps: [{{ run: ./notify }}]\n{hold}      \
         deploy:\n        image: cimg/base:current\n{deploy_needs}        after_all: true\n        \
         steps: [{{ run: ./deploy }}]\n      \
         smoke:\n        image: cimg/base:current\n        needs: [deploy]\n        steps: [{{ run: ./smoke }}]\n{extra}"
    )
}

/// The scripts the fixtures' steps run, so each is a file the job's hash reads.
fn write_scripts(repo: &FixtureRepo) {
    for script in [
        "lint", "unit", "e2e", "notify", "deploy", "smoke", "types", "migrate", "report",
        "publish", "audit",
    ] {
        repo.write(script, "echo ok\n");
    }
}

fn loaded(text: &str) -> cigen::schema::CigenConfig {
    let repo = FixtureRepo::new();
    write_scripts(&repo);
    repo.write(".cigen/config.yml", text);
    cigen::config::load(&repo.path().join(".cigen")).unwrap_or_else(|errors| panic!("{errors:?}"))
}

fn after(config: &cigen::schema::CigenConfig, job: &str) -> Vec<String> {
    config.jobs[job].after.clone()
}

#[test]
fn after_all_waits_for_every_gating_job_and_nothing_downstream() {
    let config = loaded(&cigen_yml("circleci", true, ""));
    // Not `notify` (gates: false), the approval, the other `after_all` job, or `smoke`, which
    // waits for the deploy.
    assert_eq!(after(&config, "deploy"), ["e2e", "lint", "unit"]);
    assert_eq!(after(&config, "hold"), ["e2e", "lint", "unit"]);
    assert_eq!(after(&config, "notify"), ["e2e"]);
    assert!(after(&config, "smoke").is_empty());
    // Waited for as if written in `after`: in `needs` too.
    for job in ["e2e", "lint", "unit", "hold"] {
        assert!(
            config.jobs["deploy"].needs.contains(&job.to_string()),
            "{job}"
        );
    }
}

#[test]
fn a_new_ci_job_joins_the_wait_and_a_written_after_stays() {
    let extra =
        "      types:\n        image: cimg/base:current\n        steps: [{ run: ./types }]\n";
    let config = loaded(&cigen_yml("github", false, extra));
    assert_eq!(after(&config, "deploy"), ["e2e", "lint", "types", "unit"]);

    // An entry written in `after` comes first, once; one in `needs` isn't added.
    let written = cigen_yml("github", false, extra).replace(
        "        after_all: true\n",
        "        after: [types]\n        needs: [lint]\n        after_all: true\n",
    );
    let config = loaded(&written);
    assert_eq!(after(&config, "deploy"), ["types", "e2e", "unit"]);
}

#[test]
fn a_job_upstream_of_the_deploy_through_another_is_left_out() {
    // `migrate` waits for the deploy through `smoke`: adding it would make a cycle.
    let extra = "      migrate:\n        image: cimg/base:current\n        needs: [smoke]\n        steps: [{ run: ./migrate }]\n";
    let config = loaded(&cigen_yml("github", false, extra));
    assert_eq!(after(&config, "deploy"), ["e2e", "lint", "unit"]);
}

#[test]
fn approvals_other_after_all_jobs_and_other_workflows_are_each_left_out() {
    // Each on its own: an approval nothing else excludes, an `after_all` job that isn't an
    // approval and doesn't need the deploy, and a job of another workflow.
    let extra = "      hold_docs:\n        circleci: { type: approval }\n        needs: [lint]\n      \
                 report:\n        image: cimg/base:current\n        after_all: true\n        steps: [{ run: ./report }]\n  \
                 release:\n    jobs:\n      publish:\n        image: cimg/base:current\n        steps: [{ run: ./publish }]\n";
    let config = loaded(&cigen_yml("circleci", false, extra));
    assert_eq!(after(&config, "deploy"), ["e2e", "lint", "unit"]);
    // `smoke` waits for `deploy`, not for `report`.
    assert_eq!(after(&config, "report"), ["e2e", "lint", "smoke", "unit"]);
}

/// The generated CircleCI workflow entries' `requires`, by job.
fn requires_of(main: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let config: Value = serde_yaml::from_str(main).unwrap();
    let mut found = std::collections::BTreeMap::new();
    for entry in config["workflows"]["ci"]["jobs"].as_sequence().unwrap() {
        let Value::Mapping(map) = entry else { continue };
        let (name, body) = map.iter().next().unwrap();
        let name = body["name"]
            .as_str()
            .unwrap_or(name.as_str().unwrap())
            .to_string();
        let mut list: Vec<String> = body["requires"]
            .as_sequence()
            .into_iter()
            .flatten()
            .map(|value| match value {
                Value::Mapping(map) => map.keys().next().unwrap().as_str().unwrap().to_string(),
                other => other.as_str().unwrap().to_string(),
            })
            .collect();
        list.sort();
        found.insert(name, list);
    }
    found
}

#[test]
fn on_circleci_the_approval_and_the_deploy_require_every_ci_job() {
    let repo = FixtureRepo::new();
    write_scripts(&repo);
    repo.write(".cigen/config.yml", &cigen_yml("circleci", true, ""));
    repo.generate();
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let requires = requires_of(&main);
    let ci = ["e2e", "lint", "unit-1", "unit-2"];
    assert_eq!(requires["hold"], ci, "{main}");
    let mut deploy: Vec<&str> = ci.to_vec();
    deploy.push("hold");
    deploy.sort();
    assert_eq!(requires["deploy"], deploy, "{main}");
    assert_eq!(requires["smoke"], ["deploy"], "{main}");

    // A CI job with a pass leaves the plan, and its entry leaves the approval's and the deploy's
    // `requires`; the approval and the deploy stay.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.yml"), &main).unwrap();
    std::fs::create_dir_all(dir.path().join("passed")).unwrap();
    std::fs::write(dir.path().join("passed/lint"), "").unwrap();
    // The `after` edges the setup job's plan reads, from the graph as generated.
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert!(
        setup.contains("--graph .circleci/graph.yml --graph-sha256 "),
        "{setup}"
    );
    let graph_file = repo.path().join(".circleci/graph.yml");
    let graph: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&graph_file).unwrap()).unwrap();
    let edges: Vec<&str> = (graph["after"].as_sequence().unwrap().iter())
        .map(|edge| edge.as_str().unwrap())
        .collect();
    assert!(
        edges.contains(&"hold=lint") && edges.contains(&"deploy=lint"),
        "{graph:?}"
    );
    let mut args = vec![
        "plan",
        "--circleci-continue",
        "main.yml",
        "--passed",
        "passed",
        "--output",
        "planned.yml",
        "--graph",
    ];
    let graph_path = graph_file.display().to_string();
    args.push(&graph_path);
    let output = support::cigen()
        .current_dir(dir.path())
        .args(&args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let planned = std::fs::read_to_string(dir.path().join("planned.yml")).unwrap();
    let requires = requires_of(&planned);
    assert!(!requires.contains_key("lint"), "{planned}");
    assert_eq!(requires["hold"], ["e2e", "unit-1", "unit-2"], "{planned}");
    assert_eq!(
        requires["deploy"],
        ["e2e", "hold", "unit-1", "unit-2"],
        "{planned}"
    );
}

#[test]
fn on_github_the_deploy_needs_every_ci_job() {
    let repo = FixtureRepo::new();
    write_scripts(&repo);
    repo.write(".cigen/config.yml", &cigen_yml("github", false, ""));
    repo.generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let parsed: Value = serde_yaml::from_str(&workflow).unwrap();
    let mut needs: Vec<String> = parsed["jobs"]["deploy"]["needs"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .filter(|name| !name.starts_with("cigen_"))
        .collect();
    needs.sort();
    assert_eq!(needs, ["e2e", "lint", "unit-1", "unit-2"], "{workflow}");
}

#[test]
fn explain_shows_what_after_all_added() {
    let repo = FixtureRepo::new();
    write_scripts(&repo);
    repo.write(".cigen/config.yml", &cigen_yml("github", false, ""));
    repo.commit("initial");
    let output = support::cigen()
        .args(["explain", "deploy"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(text.contains("`after_all`"), "{text}");
    for job in ["e2e", "lint", "unit"] {
        assert!(text.contains(&format!("  {job} ")), "{job}: {text}");
    }
}

#[test]
fn an_approval_reached_through_an_added_job_names_after_all_in_the_help() {
    // `passed` waits for `deploy_prod`, which `after_all` added, and `deploy_prod` waits for an
    // approval: the help can't say to move a job out of an `after` the user never wrote. Each has
    // inputs, so `deploy_prod` can skip on a pass while `passed` runs (#839).
    let repo = FixtureRepo::new();
    write_scripts(&repo);
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
         lint:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps: [{ run: ./lint }]\n      \
         passed:\n        image: cimg/base:current\n        after_all: true\n        steps: [{ run: ./notify }]\n      \
         hold_prod:\n        circleci: { type: approval }\n        needs: [lint]\n      \
         deploy_prod:\n        image: cimg/base:current\n        needs: [hold_prod]\n        inputs: ['deploy/**']\n        steps: [{ run: ./deploy }]\n",
    );
    repo.commit("initial");
    let output = support::cigen()
        .args(["validate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains("`deploy_prod` in its `after` (added by `after_all`)"),
        "{text}"
    );
    assert!(
        text.contains("Set `gates: false` on `deploy_prod`") && !text.contains("from `after` to"),
        "{text}"
    );
}

#[test]
fn an_after_all_with_nothing_to_wait_for_and_an_unseen_gates_false_warn() {
    let config = loaded(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         lint:\n        image: cimg/base:current\n        gates: false\n        steps: [{ run: ./lint }]\n      \
         deploy:\n        image: cimg/base:current\n        after_all: true\n        steps: [{ run: ./deploy }]\n  \
         nightly:\n    jobs:\n      \
         audit:\n        image: cimg/base:current\n        gates: false\n        steps: [{ run: ./audit }]\n",
    );
    let warnings = cigen::config::after_all::warnings(&config);
    let codes: Vec<&str> = warnings.iter().map(|(code, _)| *code).collect();
    assert_eq!(
        codes,
        [
            cigen::config::after_all::UNSEEN_GATES,
            cigen::config::after_all::WAITS_FOR_NOTHING
        ],
        "{warnings:?}"
    );
    assert!(warnings[0].1.contains("`audit`"), "{warnings:?}");
    assert!(warnings[1].1.contains("`deploy`"), "{warnings:?}");

    // The deploying workflow above, with a job to wait for and `gates: false` seen: no warnings.
    let config = loaded(&cigen_yml("github", false, ""));
    assert!(
        cigen::config::after_all::warnings(&config).is_empty(),
        "{:?}",
        cigen::config::after_all::warnings(&config)
    );
}
