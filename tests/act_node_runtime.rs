//! The step that installs Node so JavaScript actions run under `act` (#34): GitHub's runners
//! don't need it, so a job gets it only when the config asks with `act: { node: true }`.

mod support;

use support::fixture_repo::FixtureRepo;

const STEP: &str = "Prepare Node runtime for actions";
const SCRIPT: &str = ".github/cigen/act-node.sh";

/// A job that needs Node for its actions under `act`: a container job that skips on its inputs
/// (the skip cache is a JavaScript action) and uses one itself.
fn fixture(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - uses: actions/setup-node@v4\n          - run: make\n"
        ),
    )
    .write("src/a", "a\n")
    .generate();
    repo
}

fn workflow(repo: &FixtureRepo) -> String {
    std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap()
}

#[test]
fn no_node_step_unless_the_config_asks() {
    let repo = fixture("");
    assert!(!workflow(&repo).contains(STEP), "{}", workflow(&repo));
    assert!(!repo.path().join(SCRIPT).exists());
}

#[test]
fn act_node_adds_the_step_for_jobs_whose_actions_need_node() {
    let repo = fixture("act:\n  node: true\n");
    let text = workflow(&repo);
    assert_eq!(text.matches(STEP).count(), 1, "{text}");
    // Under `act` only, and combined with the job's skip condition.
    let step = &text[text.find(STEP).unwrap()..];
    let condition = step.lines().nth(1).unwrap();
    assert!(
        condition
            .trim_start()
            .starts_with("if: (env.ACT == 'true') && (steps.cigen.outputs.run != 'false')"),
        "{condition}"
    );
    let script = std::fs::read_to_string(repo.path().join(SCRIPT)).unwrap();
    assert!(script.contains("nodejs"), "{script}");
    assert!(
        !script.contains("protobuf") && !script.contains("protoc"),
        "the step installs Node, nothing a project needs for itself: {script}"
    );
}

#[test]
fn act_takes_only_node() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nact:\n  nodes: true\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: rust:latest\n        steps:\n          - run: make\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("nodes"), "{error}");
}

#[test]
fn node_false_adds_no_step() {
    let repo = fixture("act:\n  node: false\n");
    assert!(!workflow(&repo).contains(STEP), "{}", workflow(&repo));
    assert!(!repo.path().join(SCRIPT).exists());
}

/// The step only runs under `act`, so the setting isn't part of any job's hash: turning it on
/// keeps every pass.
#[test]
fn the_setting_leaves_the_hash_unchanged() {
    let hash = |top: &str| {
        let repo = fixture(top);
        let output = support::cigen()
            .args(["hash", "--job", "build"])
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(hash(""), hash("act:\n  node: true\n"));
}

#[test]
fn act_on_circleci_is_an_error() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nact:\n  node: true\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: cimg/base:current\n        steps:\n          - run: make\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("`act:` changes only GitHub Actions workflows"),
        "{error}"
    );
}

#[test]
fn act_true_says_what_to_write() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nact: true\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: rust:latest\n        steps:\n          - run: make\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("write `act: { node: true }`"), "{error}");
}
