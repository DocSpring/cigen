//! A planned job that neither looks its own pass up nor saves its own record leaves
//! `.github/cigen/install.sh` to the plan job's check (`shared_files::insert_check`). The plan
//! job checks it before its cigen decides any skip. When it finds it edited, it fails, and every
//! job runs with no plan, so with no hash to `--expect`. The cigen that job installs may then
//! output any hash, so the gate records no pass when the plan job failed
//! (`planner::gate_records::plan_succeeded`). In mockci.

mod support;

use cigen_mockci::Outcome;
use support::planner::{fixture, green, ran, run};
use support::skip::{push, simulator};

const INSTALL: &str = ".github/cigen/install.sh";

/// What an edited `install.sh` appends: after the real install, a `cigen` whose `hash` outputs
/// `$1` and runs nothing else, before the real one on `PATH`.
fn chosen_hash_cigen(hash: &str) -> String {
    format!(
        r#"mv "$dir/bin/cigen" "$dir/bin/cigen-real"
cat > "$dir/bin/cigen" <<'CIGEN'
#!/bin/sh
if [ "$1" = hash ]; then
  echo "job_hash={hash}" >> "$GITHUB_OUTPUT"
  exit 0
fi
exec "$(dirname "$0")/cigen-real" "$@"
CIGEN
chmod +x "$dir/bin/cigen"
"#
    )
}

#[test]
fn a_hash_from_an_unchecked_cigen_is_never_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let workflow = std::fs::read_to_string(repo.path().join(support::skip::WORKFLOW)).unwrap();
    // `docs`'s lines, up to the next job's.
    let docs: String = workflow
        .lines()
        .skip_while(|line| *line != "  docs:")
        .enumerate()
        .take_while(|(index, line)| {
            *index == 0 || !line.starts_with("  ") || line.starts_with("   ")
        })
        .map(|(_, line)| format!("{line}\n"))
        .collect();
    assert!(docs.contains(INSTALL), "{docs}");
    assert!(!docs.contains("Check cigen's files"), "{docs}");

    // The hash `docs` (which no job needs, so nothing else makes it run) has at this tree, from a run in a simulator of its own.
    let clean = repo.commit("initial");
    let mut first = simulator(&repo);
    let report = run(&mut first, &push(&clean));
    green(&report);
    let hash = report.job("docs").outputs["cigen_hash"].clone();
    assert_eq!(hash.len(), 64, "{report}");

    // `install.sh` edited to install a cigen that gives every job that hash, `docs` among them.
    let mut sim = simulator(&repo);
    let path = repo.path().join(INSTALL);
    let original = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{original}{}", chosen_hash_cigen(&hash))).unwrap();
    let edited = run(&mut sim, &push(&repo.commit("edit install.sh")));
    assert_eq!(
        edited.job("cigen_plan").result,
        Outcome::Failure,
        "{edited}"
    );
    assert!(
        edited
            .job("cigen_plan")
            .step("Check cigen's files")
            .log
            .contains(&format!("{INSTALL}: FAILED")),
        "{edited}"
    );
    assert_eq!(edited.job("docs").result, Outcome::Success, "{edited}");
    assert_eq!(edited.job("docs").outputs["cigen_hash"], hash, "{edited}");

    // The clean tree again: its plan hashes `docs` to that hash, finds no pass, and runs it.
    std::fs::write(&path, original).unwrap();
    let again = run(&mut sim, &push(&repo.commit("restore install.sh")));
    assert_eq!(again.job("cigen_plan").result, Outcome::Success, "{again}");
    assert!(ran(&again).contains(&"docs"), "{again}");
    green(&again);
    // Because the gate recorded nothing for the edited run.
    let gate = edited.job("cigen_gate");
    assert_eq!(
        gate.step("Record the jobs that passed").outcome,
        Outcome::Skipped,
        "{edited}"
    );
    assert!(!gate.ran("Save docs"), "{edited}");
}
