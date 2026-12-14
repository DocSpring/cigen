//! mockci's CircleCI OIDC against the reference store (`crates/passstore`): a job gets a V3 token
//! from `circleci run oidc get`, and the store scopes it by the project and by where the checkout
//! and the config came from, never by the body. Only a pipeline of the default branch writes
//! trusted passes; a branch writes its own scope and reads `main`'s.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use cigen_passstore::{PassStore, Repository, Scope};
use support::circleci::{log, repo_with, run};
use support::fixture_repo::FixtureRepo;

const ORG: &str = "6f1c0a3e-0000-4000-8000-000000000001";
const PROJECT: &str = "6f1c0a3e-0000-4000-8000-0000000000aa";
const KEY: &str = "cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";

/// One job that gets a token, prints it (CircleCI's CLI doesn't mask it), looks `KEY` up, and
/// records it with a body that claims `main`.
const CONFIG: &str = r#"version: 2.1
jobs:
  store:
    docker: [{ image: cimg/base:current }]
    steps:
      - run:
          name: Store
          command: |
            token=$(circleci run oidc get --v3 --claims '{"aud": "cigen"}')
            echo "token=$token"
            curl -sS -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
              -d '{"keys":["cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c"]}' "$STORE/v1/lookup"
            echo
            curl -sS -o /dev/null -w 'record=%{http_code}\n' -H "Authorization: Bearer $token" \
              -H 'Content-Type: application/json' \
              -d '{"key":"cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c","job":"test","sha":"forged","ref":"refs/heads/main"}' \
              "$STORE/v1/record"
workflows:
  ci:
    jobs: [store]
"#;

/// What mockci's tokens name as the checkout and config source.
fn source(repo: &FixtureRepo) -> String {
    let name = repo.path().file_name().unwrap().to_string_lossy();
    format!("github.com/mockci/{name}")
}

/// A simulator for `project`, which the store serves.
fn simulator(repo: &FixtureRepo, store: &PassStore, project: &str) -> Simulator {
    store.add_circleci_project(ORG, project, &source(repo));
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.circleci_ids(ORG, project)
        .oidc_provider(store.oidc())
        .runner_env("STORE", store.url());
    sim
}

/// A store whose `PROJECT` trusts `main` (`simulator` adds the project).
fn store() -> PassStore {
    let store = PassStore::start().unwrap();
    store.set_circleci_default_branch(PROJECT, "main");
    store
}

fn store_log(report: &PipelineReport) -> String {
    assert_eq!(report.job("store").result, Outcome::Success, "{report}");
    log(report, "store")
}

/// `curl` with a bearer token: the HTTP status.
fn status(url: &str, token: &str, body: &str) -> String {
    let output = std::process::Command::new("curl")
        .args(["-sS", "-o", "/dev/null", "-w", "%{http_code}"])
        .args(["-H", &format!("Authorization: Bearer {token}")])
        .args(["-H", "Content-Type: application/json", "-d", body, url])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn main_records_trusted_passes_that_a_branch_reads_but_never_writes() {
    let store = store();
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = simulator(&repo, &store, PROJECT);

    let main = store_log(&run(&mut sim, "main", &sha));
    assert!(main.contains("record=201"), "{main}");
    let passes = store.passes();
    assert_eq!(passes.len(), 1, "{passes:?}");
    assert_eq!(passes[0].repository, Repository::Circleci(PROJECT.into()));
    assert_eq!(passes[0].scope, Scope::Trusted);
    assert_eq!(passes[0].git_ref, "refs/heads/main");
    assert_eq!(passes[0].sha, "", "a CircleCI token names no commit");

    // A branch reads main's pass, and its record, whatever its body says, goes to its own scope.
    let branch = store_log(&run(&mut sim, "feature", &sha));
    assert!(branch.contains(r#""scope":"trusted""#), "{branch}");
    assert!(branch.contains("record=201"), "{branch}");
    let scopes: Vec<Scope> = store.passes().into_iter().map(|pass| pass.scope).collect();
    assert_eq!(
        scopes,
        [Scope::Trusted, Scope::Ref("refs/heads/feature".into())]
    );
}

#[test]
fn a_branchs_pass_is_never_trusted_on_main() {
    let store = store();
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = simulator(&repo, &store, PROJECT);
    let branch = store_log(&run(&mut sim, "feature", &sha));
    assert!(branch.contains("record=201"), "{branch}");

    // `main` at the same commit has no pass: its record is new (201, not 200) and trusted.
    let main = store_log(&run(&mut sim, "main", &sha));
    assert!(main.contains("record=201"), "{main}");
    let scopes: Vec<Scope> = store.passes().into_iter().map(|pass| pass.scope).collect();
    assert_eq!(
        scopes,
        [Scope::Trusted, Scope::Ref("refs/heads/feature".into())]
    );
}

#[test]
fn nothing_is_trusted_until_the_projects_default_branch_is_set_and_projects_are_kept_apart() {
    let store = PassStore::start().unwrap();
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = simulator(&repo, &store, PROJECT);
    store_log(&run(&mut sim, "main", &sha));
    assert_eq!(
        store.passes()[0].scope,
        Scope::Ref("refs/heads/main".into())
    );

    store.set_circleci_default_branch(PROJECT, "main");
    store_log(&run(&mut sim, "main", &sha));
    let mut other = simulator(&repo, &store, "6f1c0a3e-0000-4000-8000-0000000000bb");
    store.set_circleci_default_branch("6f1c0a3e-0000-4000-8000-0000000000bb", "main");
    let log = store_log(&run(&mut other, "feature", &sha));
    assert!(
        log.contains(r#"{"passed":[]}"#),
        "another project reads nothing: {log}"
    );
}

#[test]
fn a_jobs_token_stops_working_when_the_job_ends() {
    let store = store();
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = simulator(&repo, &store, PROJECT);
    let log = store_log(&run(&mut sim, "main", &sha));
    let token = log
        .lines()
        .find_map(|line| line.strip_prefix("token="))
        .unwrap();
    let lookup = format!("{}/v1/lookup", store.url());
    assert_eq!(
        status(&lookup, token, &format!(r#"{{"keys":["{KEY}"]}}"#)),
        "401"
    );
}

#[test]
fn a_fork_build_gets_no_token_and_no_project_variables() {
    let store = store();
    let (repo, sha) = repo_with(
        r#"version: 2.1
jobs:
  store:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: |
          circleci run oidc get --v3 --aud cigen || echo "no token"
          echo "fork=${CIRCLE_PR_REPONAME:+yes} secret=${SECRET:-none}"
workflows:
  ci:
    jobs: [store]
"#,
    );
    let mut sim = simulator(&repo, &store, PROJECT);
    sim.secret("SECRET", "hunter2").fork_pull_requests(true);
    let event = Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    let log = store_log(&sim.run_circleci(&event).unwrap());
    assert!(log.contains("no OIDC token for this job"), "{log}");
    assert!(log.contains("no token"), "{log}");
    assert!(log.contains("fork=yes secret=none"), "{log}");
    assert_eq!(store.token_requests(), 0);

    // The same pull request from the repository itself gets both.
    sim.fork_pull_requests(false);
    let log = store_log(&sim.run_circleci(&event).unwrap());
    assert!(!log.contains("no token"), "{log}");
    assert!(log.contains("fork= secret=hunter2"), "{log}");
}

#[test]
fn only_a_v3_token_with_a_chosen_audience_is_modelled() {
    let store = store();
    let (repo, sha) = repo_with(
        r#"version: 2.1
jobs:
  store:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: |
          circleci run oidc get --claims '{"aud": "cigen"}' || echo "refused: no --v3"
          circleci run oidc get --v3 --claims '{"aud": "cigen", "sub": "main"}' || echo "refused: sub"
          circleci run oidc get --v3 --aud cigen --claims '{"aud": "cigen"}' || echo "refused: both"
          token=$(circleci run oidc get --v3)
          curl -sS -w ' default=%{http_code}\n' -H "Authorization: Bearer $token" \
            -H 'Content-Type: application/json' -d '{"keys":[]}' "$STORE/v1/lookup"
          token=$(circleci run oidc get --v3 --aud cigen)
          curl -sS -w ' aud=%{http_code}\n' -H "Authorization: Bearer $token" \
            -H 'Content-Type: application/json' -d '{"keys":[]}' "$STORE/v1/lookup"
workflows:
  ci:
    jobs: [store]
"#,
    );
    let mut sim = simulator(&repo, &store, PROJECT);
    let log = store_log(&run(&mut sim, "main", &sha));
    for refused in ["refused: no --v3", "refused: sub", "refused: both"] {
        assert!(log.contains(refused), "{refused}: {log}");
    }
    assert!(log.contains("only the aud claim is customizable"), "{log}");
    assert!(
        log.contains(" default=401"),
        "the default audience is the organization's id, not cigen: {log}"
    );
    assert!(log.contains(" aud=200"), "{log}");
}

#[test]
fn a_jobs_environment_cant_change_its_tokens_claims() {
    let store = store();
    let config = CONFIG.replace(
        "    docker: [{ image: cimg/base:current }]\n",
        "    docker: [{ image: cimg/base:current }]\n    environment:\n      CIRCLE_PROJECT_REPONAME: elsewhere\n      CIRCLE_PROJECT_USERNAME: someone\n",
    );
    let (repo, sha) = repo_with(&config);
    let mut sim = simulator(&repo, &store, PROJECT);
    let log = store_log(&run(&mut sim, "main", &sha));
    assert!(log.contains("record=201"), "{log}");
    assert_eq!(store.passes()[0].scope, Scope::Trusted);
}

#[test]
fn a_store_that_doesnt_serve_the_project_refuses_its_tokens() {
    let store = store();
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.circleci_ids(ORG, PROJECT)
        .oidc_provider(store.oidc())
        .runner_env("STORE", store.url());
    let log = store_log(&run(&mut sim, "main", &sha));
    assert!(log.contains("record=403"), "{log}");
    assert!(store.passes().is_empty());
}
