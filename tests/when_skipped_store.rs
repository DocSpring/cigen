//! A stand-in under the pass store (#642): the commit the store recorded with the pass (its
//! `sha`) reaches `CIGEN_SKIPPED_PASSED_SHA`, beside the job's hash.

mod support;

use cigen_mockci::Outcome;
use cigen_passstore::PassStore;
use support::fixture_repo::FixtureRepo;
use support::pass_store::REPOSITORY_ID;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

#[test]
fn the_stand_in_reads_the_commit_the_store_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(REPOSITORY_ID, "main");
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\npass_store:\n  url: {}\nworkflows:\n  ci:\n    skip: planner\n    \
             jobs:\n      lint:\n        inputs: ['src/**']\n        when_skipped:\n          \
             checkout: true\n          steps:\n            \
             - run: {{ name: Report, command: sh report.sh }}\n        steps:\n          \
             - run: {{ name: Lint, command: sh src/lint.sh }}\n",
            store.url()
        ),
    )
    .write("src/lint.sh", "echo lint\n")
    .write(
        "report.sh",
        "echo \"hash=[$CIGEN_SKIPPED_HASH] sha=[$CIGEN_SKIPPED_PASSED_SHA]\"\n",
    )
    .generate();
    let mut sim = simulator(&repo);
    sim.repository_ids(REPOSITORY_ID, 7);
    sim.oidc_provider(store.oidc());

    let first = repo.commit("initial");
    let report = run(&mut sim, &push(&first));
    green(&report);
    assert_eq!(report.job("lint").result, Outcome::Success, "{report}");
    let passes = store.passes();
    let [pass] = passes.as_slice() else {
        panic!("one pass: {passes:?}");
    };

    let report = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
    green(&report);
    let log = &report.job("cigen_skipped_lint").step("Report").log;
    let line = (log.lines())
        .find(|line| line.starts_with("hash="))
        .unwrap_or_else(|| panic!("no report line in\n{report}"));
    let hash = line
        .strip_prefix("hash=[")
        .and_then(|rest| rest.split(']').next())
        .unwrap();
    assert_eq!(hash.len(), 64, "{line}");
    assert_eq!(line, format!("hash=[{hash}] sha=[{first}]"), "{report}");
    assert_eq!(pass.sha, first, "the store recorded the passing commit");
}
