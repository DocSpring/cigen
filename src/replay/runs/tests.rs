use super::{CigenSource, entries, version_numbers};
use crate::schema::{Arch, CigenConfig, Platform, RunnerOs};

const RELEASE: CigenSource = CigenSource::Release { windows: true };
const LINUX_JOB: CigenSource = CigenSource::Job(Some(Platform {
    os: RunnerOs::Linux,
    arch: Some(Arch::X64),
}));
const WINDOWS_JOB: CigenSource = CigenSource::Job(Some(Platform {
    os: RunnerOs::Windows,
    arch: Some(Arch::X64),
}));
use crate::schema::Job;
use crate::schema::matrix_entries;

fn job(github: &str) -> Job {
    let text = format!("image: '${{{{ matrix.os }}}}'\ngithub:\n{github}");
    serde_yaml::from_str(&text).expect("a job")
}

fn count(matrix: &str) -> Option<usize> {
    matrix_entries(&serde_yaml::from_str(matrix).unwrap()).map(|e| e.len())
}

#[test]
fn a_matrix_counts_its_entries_as_github_builds_them() {
    assert_eq!(count("{ rust: [a, b], os: [x, y, z] }"), Some(6));
    assert_eq!(
        count("{ rust: [a, b], os: [x, y], exclude: [{ rust: a, os: x }] }"),
        Some(3)
    );
    // Merged into the matching combination, or added when it would overwrite one.
    assert_eq!(
        count("{ rust: [a, b], include: [{ rust: a, extra: 1 }] }"),
        Some(2)
    );
    assert_eq!(count("{ rust: [a, b], include: [{ rust: c }] }"), Some(3));
    assert_eq!(count("{ include: [{ os: x }, { os: y }] }"), Some(2));
}

/// Case is folded as .NET's `OrdinalIgnoreCase` folds it: each character by its simple
/// uppercase. So the Kelvin sign and `k`, or `ẞ` and `ß`, stay apart, while `ſ` is `S` and `σ`
/// is `ς`.
#[test]
fn case_folds_by_each_characters_simple_uppercase() {
    assert_eq!(count("{ v: [\u{212A}], exclude: [{ v: k }] }"), Some(1));
    assert_eq!(count("{ v: [ẞ], exclude: [{ v: ß }] }"), Some(1));
    assert_eq!(
        count("{ ſ: [ubuntu-latest], include: [{ S: windows-latest }] }"),
        Some(2)
    );
    assert_eq!(count("{ os: [σ, b], exclude: [{ os: ς }] }"), Some(1));
}

/// An include that matches an entry only adds its keys that aren't the matrix's own, never
/// writing over a dimension's value, and its dimension keys are told ignoring case
/// (GitHub's `MatrixBuilder`).
#[test]
fn an_include_only_adds_keys_and_tells_dimensions_ignoring_case() {
    use crate::schema::matrix_entries;
    let entries = |matrix: &str| matrix_entries(&serde_yaml::from_str(matrix).unwrap()).unwrap();
    let partial = entries(
        "{ runner: [[self-hosted, windows]], include: [{ runner: [self-hosted], extra: x }] }",
    );
    assert_eq!(partial.len(), 1);
    assert_eq!(
        partial[0].get("runner"),
        Some(&serde_yaml::from_str("[self-hosted, windows]").unwrap())
    );
    assert_eq!(partial[0].get("extra").and_then(|v| v.as_str()), Some("x"));
    // Two includes adding the same key in different case: the later value wins, under the
    // first key's casing, as GitHub's case-insensitive dictionary keeps it.
    let cased = entries("{ os: [a], include: [{ R: ubuntu-latest }, { r: windows-latest }] }");
    assert_eq!(cased.len(), 1);
    assert_eq!(cased[0].len(), 2, "{cased:?}");
    assert_eq!(
        cased[0].get("R").and_then(|v| v.as_str()),
        Some("windows-latest")
    );
    // A key that isn't a string is told by its text: `1:` is a dimension.
    assert_eq!(count("{ 1: [a], include: [{ 1: b }] }"), Some(2));
    // Case is folded beyond ASCII.
    assert_eq!(count("{ ös: [x], include: [{ ÖS: y }] }"), Some(2));
    assert_eq!(
        count("{ os: [Ärger, b], exclude: [{ os: ärger }] }"),
        Some(1)
    );
    // `OS` is the `os` dimension, so a value that doesn't match makes an entry of its own.
    assert_eq!(
        count("{ os: [ubuntu-latest], include: [{ OS: windows-latest }] }"),
        Some(2)
    );
}

/// GitHub compares an `exclude` or `include` entry leaf by leaf with `==`: a nested object
/// matches partially, strings ignore case, and a number matches its text.
#[test]
fn exclude_and_include_match_as_github_compares() {
    let nested = "{ node: [{ version: 20, env: a }, { version: 22, env: b }], os: [x, y]";
    assert_eq!(
        count(&format!(
            "{nested}, exclude: [{{ node: {{ version: 20 }} }}] }}"
        )),
        Some(2)
    );
    assert_eq!(
        count("{ os: [Linux, windows], exclude: [{ os: linux }] }"),
        Some(1)
    );
    assert_eq!(count("{ rust: [1, 2], exclude: [{ rust: '1' }] }"), Some(1));
    assert_eq!(
        count("{ flag: [true, false], exclude: [{ flag: 'yes' }] }"),
        Some(2)
    );
    // An include whose original values match only partially or in another case still merges.
    assert_eq!(
        count(&format!(
            "{nested}, include: [{{ node: {{ env: A }}, extra: 1 }}] }}"
        )),
        Some(4)
    );
}

#[test]
fn a_matrix_from_an_expression_isnt_counted() {
    assert_eq!(count("'${{ fromJSON(needs.plan.outputs.matrix) }}'"), None);
    assert_eq!(count("{ rust: '${{ fromJSON(inputs.rust) }}' }"), None);
    let entries = entries(
        &CigenConfig::default(),
        &job("  strategy:\n    matrix: '${{ fromJSON(x) }}'\n"),
        RELEASE,
    );
    assert_eq!((entries.count, entries.listed), (1, false));
}

#[test]
fn runs_on_another_os_than_the_install_job_are_counted() {
    let matrix = job(
        "  strategy:\n    matrix:\n      include:\n        - { os: ubuntu-latest }\n        - { os: windows-latest }\n        - { os: macos-15 }\n",
    );
    assert_eq!(
        (
            entries(&CigenConfig::default(), &matrix, RELEASE).count,
            entries(&CigenConfig::default(), &matrix, RELEASE).no_cigen
        ),
        (3, 0)
    );
    assert_eq!(
        entries(&CigenConfig::default(), &matrix, LINUX_JOB).no_cigen,
        2
    );
    assert_eq!(
        entries(&CigenConfig::default(), &matrix, WINDOWS_JOB).no_cigen,
        2
    );
    // Labels name the OS; a runner cigen can't resolve can't run the build either.
    for (runs_on, no_cigen) in [
        ("[self-hosted, windows, x64]", 1),
        ("{ group: builders, labels: [windows-2025] }", 1),
        ("[self-hosted, linux]", 0),
    ] {
        let job = job(&format!("  runs-on: {runs_on}\n"));
        assert_eq!(
            entries(&CigenConfig::default(), &job, LINUX_JOB).no_cigen,
            no_cigen,
            "{runs_on}"
        );
    }
    // A runner from an expression can't be told, under any install.
    let job = job("  runs-on: '${{ inputs.runner }}'\n");
    for source in [LINUX_JOB, RELEASE] {
        let entries = entries(&CigenConfig::default(), &job, source);
        assert_eq!((entries.no_cigen, entries.unresolved), (0, 1));
    }
}

#[test]
fn without_a_windows_release_windows_runs_cant_install_cigen() {
    let matrix = job(
        "  strategy:\n    matrix:\n      os: [ubuntu-latest, windows-latest, '${{ inputs.os }}']\n",
    );
    let old = CigenSource::Release { windows: false };
    let counts = |source| {
        let entries = entries(&CigenConfig::default(), &matrix, source);
        (entries.no_cigen, entries.unresolved)
    };
    // The entry from an expression can't be told, with a Windows release or without.
    assert_eq!(counts(old), (1, 1));
    assert_eq!(counts(RELEASE), (0, 1));
    // An install job whose platform cigen can't tell serves only Linux runs.
    assert_eq!(counts(CigenSource::Job(None)), (1, 1));
    assert_eq!(version_numbers("v0.2.1-rc.1"), [0, 2, 1]);
    assert!(version_numbers("0.10.0") > version_numbers("0.2.1"));
    assert!(version_numbers("0.2.0") < version_numbers("0.2.1"));
}
