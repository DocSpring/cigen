//! `cigen validate` warns about an include input that matches no tracked file (#449): a
//! misspelled path leaves the file the job really reads out of its hash, so a commit that
//! changes only that file skips the job. A literal path that matches nothing is warned about,
//! with a tracked file of the same name; a glob only when its fixed folder doesn't exist, since a
//! glob may be meant for files added later. A file git doesn't track yet isn't warned about. `--strict` fails on any warning.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github
input_groups:
  locales:
    - 'web/src/locales/**'
workflows:
  ci:
    jobs:
      lint_locales:
        image: ubuntu-latest
        inputs: ['/lit-localize.json', '@locales', 'src/**', '**/*.future', 'app.ts']
        steps: [{ run: make lint }]
";

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("web/lit-localize.json", "{}\n")
        .write("web/src/app.ts", "app\n")
        .write("src/lib.rs", "lib\n");
    repo.commit("initial");
    repo
}

fn validate(repo: &FixtureRepo, args: &[&str]) -> (bool, Value) {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .args(args)
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
    (output.status.success(), report)
}

fn unmatched(report: &Value) -> Vec<String> {
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "input_matches_nothing")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn an_input_that_matches_nothing_is_a_warning() {
    let repo = repo();
    let (valid, report) = validate(&repo, &[]);
    assert!(valid, "{report:#}");
    assert_eq!(
        unmatched(&report),
        [
            "job `lint_locales` input `/lit-localize.json` matches no file git tracks: did you mean \
             `web/lit-localize.json`?",
            "job `lint_locales` input `web/src/locales/**` (in @locales) matches no file git tracks, \
             and there's no folder `web/src/locales/`",
        ],
        "{report:#}"
    );
}

/// The job's only real input is misspelled: `--strict` fails on the warning.
#[test]
fn strict_fails_on_a_warning() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &CONFIG.replace(
            "['/lit-localize.json', '@locales', 'src/**', '**/*.future', 'app.ts']",
            "['web/lit-localise.json']",
        ),
    )
    .write("web/lit-localize.json", "{}\n");
    repo.commit("initial");
    let (valid, report) = validate(&repo, &[]);
    assert!(valid, "{report:#}");
    assert_eq!(unmatched(&report).len(), 1, "{report:#}");
    let (valid, report) = validate(&repo, &["--strict"]);
    assert!(!valid, "{report:#}");
    assert_eq!(report["valid"], false, "{report:#}");
    // Text output says why.
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--strict"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("matches no file git tracks"), "{said}");
    assert!(said.contains("--strict"), "{said}");
}

/// With every input matching, `--strict` passes.
#[test]
fn strict_passes_without_warnings() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &CONFIG.replace(
            "['/lit-localize.json', '@locales', 'src/**', '**/*.future', 'app.ts']",
            "['web/lit-localize.json', 'web/src/**']",
        ),
    )
    .write("web/lit-localize.json", "{}\n")
    .write("web/src/app.ts", "app\n");
    repo.commit("initial");
    let (valid, report) = validate(&repo, &["--strict"]);
    assert!(valid, "{report:#}");
    assert_eq!(report["warnings"], serde_json::json!([]), "{report:#}");
}

/// A file or folder on disk that git doesn't track yet is about to be added: no warning.
#[test]
fn an_input_not_committed_yet_is_no_warning() {
    let repo = repo();
    repo.write("lit-localize.json", "{}\n")
        .write("web/src/locales/en.json", "{}\n");
    let (valid, report) = validate(&repo, &[]);
    assert!(valid, "{report:#}");
    assert_eq!(unmatched(&report), Vec::<String>::new(), "{report:#}");
}

/// An ignored file CI's checkout never has doesn't silence the warning: a stale local copy with
/// the misspelled name, or a build output folder.
#[test]
fn an_ignored_file_with_the_name_is_still_a_warning() {
    let repo = repo();
    repo.write(".gitignore", "/lit-localize.json\n/web/src/locales/\n")
        .write("lit-localize.json", "{}\n")
        .write("web/src/locales/en.json", "{}\n");
    repo.commit("ignore");
    let (valid, report) = validate(&repo, &[]);
    assert!(valid, "{report:#}");
    assert_eq!(unmatched(&report).len(), 2, "{report:#}");
}

fn notes(report: &Value) -> Vec<String> {
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "input_glob_matches_nothing")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

/// #519: a glob whose folder exists but that matches nothing gets a note, naming the job and
/// the input, which `generate` prints too. It may be meant for files added later, so it
/// doesn't fail `--strict`.
#[test]
fn a_glob_that_matches_nothing_yet_gets_a_note_that_strict_allows() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &CONFIG.replace(
            "['/lit-localize.json', '@locales', 'src/**', '**/*.future', 'app.ts']",
            "['src/**', '**/*.future', 'src/**/*.yaml']",
        ),
    )
    .write("src/lib.rs", "lib\n");
    repo.commit("initial");
    let (valid, report) = validate(&repo, &["--strict"]);
    assert!(valid, "{report:#}");
    assert_eq!(report["valid"], true, "{report:#}");
    assert_eq!(unmatched(&report), Vec::<String>::new(), "{report:#}");
    assert_eq!(
        notes(&report),
        [
            "`**/*.future` (job `lint_locales`) matches no file git tracks yet; if it should, check \
             its path and any link on the way",
            "`src/**/*.yaml` (job `lint_locales`) matches no file git tracks yet; if it should, \
             check its path and any link on the way",
        ],
        "{report:#}"
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains(
            "warning: `src/**/*.yaml` (job `lint_locales`) matches no file git tracks yet"
        ),
        "{said}"
    );
}

/// A glob in an input group names the group; a glob that matches files gets no note.
#[test]
fn a_note_names_the_input_group() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &CONFIG.replace("'web/src/locales/**'", "'web/src/**/*.json'"),
    )
    .write("web/lit-localize.json", "{}\n")
    .write("web/src/app.ts", "app\n")
    .write("src/lib.rs", "lib\n");
    repo.commit("initial");
    let (_, report) = validate(&repo, &[]);
    assert_eq!(
        notes(&report),
        [
            "`web/src/**/*.json` (job `lint_locales`, in @locales) matches no file git tracks yet; if \
             it should, check its path and any link on the way",
            "`**/*.future` (job `lint_locales`) matches no file git tracks yet; if it should, check \
             its path and any link on the way",
        ],
        "{report:#}"
    );
}

/// Files on disk git doesn't track yet are about to be added: a glob matching them gets no
/// note, as a path naming one gets no warning.
#[test]
fn a_glob_matching_files_not_committed_yet_gets_no_note() {
    let repo = repo();
    repo.write("web/data/x.future", "soon\n");
    let (_, report) = validate(&repo, &[]);
    assert_eq!(notes(&report), Vec::<String>::new(), "{report:#}");
}
