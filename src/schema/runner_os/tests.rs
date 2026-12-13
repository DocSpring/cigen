use super::*;

fn oses(runs_on: Option<&str>, image: &str, strategy: Option<&str>) -> Vec<Option<RunnerOs>> {
    let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
    runner_oses(
        runs_on.map(parse).as_ref(),
        image,
        false,
        strategy.map(parse).as_ref(),
    )
}

use RunnerOs::{Linux, MacOs, Windows};

#[test]
fn depot_labels_name_their_platform() {
    use super::super::platform::Arch::{Arm64, X64};
    let platform = |runs_on: &str| {
        let runs_on = Value::String(runs_on.into());
        runner_platforms(Some(&runs_on), "", false, None)[0].unwrap()
    };
    for (label, os, arch) in [
        ("depot-ubuntu-24.04", Linux, X64),
        ("depot-ubuntu-24.04-16", Linux, X64),
        ("depot-ubuntu-24.04-arm", Linux, Arm64),
        ("depot-ubuntu-24.04-arm-16", Linux, Arm64),
        ("depot-ubuntu-latest", Linux, X64),
        ("depot-windows-2025", Windows, X64),
        ("depot-windows-2022-8", Windows, X64),
        ("depot-windows-latest", Windows, X64),
        ("depot-macos-15", MacOs, Arm64),
        ("depot-macos-26", MacOs, Arm64),
        ("depot-macos-latest", MacOs, Arm64),
    ] {
        let platform = platform(label);
        assert_eq!((platform.os, platform.arch), (os, Some(arch)), "{label}");
    }
}

/// A `depot-` label Depot doesn't document names no platform cigen can trust, so the run
/// can't be told: it always runs, and never takes the install job's build.
#[test]
fn an_undocumented_depot_label_is_unresolved() {
    for label in [
        "depot-macos-13",
        "depot-ubuntu-24.04-gpu",
        "depot-ubuntu-24.04-2",
        "depot-windows-2019",
        "depot-ubuntu-latest-8",
        "depot-",
    ] {
        let runs_on = Value::String(label.into());
        assert_eq!(
            runner_platforms(Some(&runs_on), "", false, None),
            [None],
            "{label}"
        );
        assert_eq!(
            runner_platforms(None, label, false, None),
            [None],
            "image: {label}"
        );
        assert_eq!(
            runner_platforms(Some(&runs_on), "", true, None),
            [None],
            "container on {label}"
        );
    }
    // An image named like Depot is still an image, run in a container on Linux.
    for image in [
        "depot-ubuntu:24.04",
        "depot/ubuntu",
        "ghcr.io/x/depot-ubuntu",
    ] {
        assert_eq!(oses(None, image, None), [Some(Linux)], "{image}");
    }
}

#[test]
fn labels_and_images_name_the_os() {
    assert_eq!(oses(None, "windows-latest", None), [Some(Windows)]);
    assert_eq!(oses(None, "windows-11-arm", None), [Some(Windows)]);
    assert_eq!(oses(None, "macos-15", None), [Some(MacOs)]);
    assert_eq!(oses(None, "ubuntu-latest", None), [Some(Linux)]);
    assert_eq!(oses(None, "", None), [Some(Linux)]);
    assert_eq!(oses(None, "rust:latest", None), [Some(Linux)]);
    assert_eq!(
        oses(Some("windows-2022"), "rust:latest", None),
        [Some(Windows)]
    );
    assert_eq!(
        oses(Some("[self-hosted, Windows, X64]"), "", None),
        [Some(Windows)]
    );
    assert_eq!(oses(Some("[self-hosted, macOS]"), "", None), [Some(MacOs)]);
    assert_eq!(oses(Some("[self-hosted, gpu]"), "", None), [Some(Linux)]);
    assert_eq!(
        oses(Some("{group: big, labels: [windows-latest]}"), "", None),
        [Some(Windows)]
    );
    // A group without labels names no OS: it can hold Windows or self-hosted runners.
    assert_eq!(oses(Some("{group: big}"), "", None), [None]);
    assert_eq!(oses(Some("{group: big, labels: []}"), "", None), [None]);
    // A group that is still an expression could be any runner, with or without `labels: []`.
    assert_eq!(oses(Some("{group: '${{ vars.GROUP }}'}"), "", None), [None]);
    assert_eq!(
        oses(Some("{group: '${{ vars.GROUP }}', labels: []}"), "", None),
        [None]
    );
    assert_eq!(
        oses(
            Some("{group: '${{ vars.GROUP }}', labels: [macos-15]}"),
            "",
            None
        ),
        [Some(MacOs)]
    );
    let groups = Some("matrix:\n  group: [big, small]");
    assert_eq!(
        oses(Some("{group: '${{ matrix.group }}'}"), "", groups),
        [None, None]
    );
    assert_eq!(
        runner_oses(None, "windows-latest", true, None),
        [Some(Linux)],
        "a container job runs on Linux"
    );
}

#[test]
fn a_matrix_runner_is_resolved_per_entry() {
    let matrix = Some("matrix:\n  os: [ubuntu-latest, windows-latest, macos-15]");
    let expected = [Some(Linux), Some(Windows), Some(MacOs)];
    assert_eq!(oses(None, "${{ matrix.os }}", matrix), expected);
    assert_eq!(oses(Some("${{ matrix.os }}"), "", matrix), expected);
    assert_eq!(oses(Some("${{matrix.os}}"), "", matrix), expected);
    // Contexts ignore case, and a key can be indexed.
    assert_eq!(oses(Some("${{ matrix.OS }}"), "", matrix), expected);
    assert_eq!(oses(Some("${{ matrix['os'] }}"), "", matrix), expected);
    assert_eq!(oses(Some("${{ matrix[\"os\"] }}"), "", matrix), expected);
    // A list of labels as a matrix value.
    let lists = Some("matrix:\n  runner: [[self-hosted, windows], [self-hosted, linux]]");
    assert_eq!(
        oses(Some("${{ matrix.runner }}"), "", lists),
        [Some(Windows), Some(Linux)]
    );
    let include = Some("matrix:\n  include:\n    - os: windows-latest\n    - os: ubuntu-latest");
    assert_eq!(
        oses(None, "${{ matrix.os }}", include),
        [Some(Windows), Some(Linux)]
    );
}

#[test]
fn a_nested_matrix_key_is_resolved_per_entry() {
    // pydantic's shape: each entry's runner under `platform`.
    let matrix = Some(
        "matrix:\n  platform:\n    - { name: linux, runs-on: ubuntu-latest }\n    - { name: windows, runs-on: windows-latest }\n    - { name: mac, runs-on: macos-15 }",
    );
    assert_eq!(
        oses(Some("${{ matrix.platform.runs-on }}"), "", matrix),
        [Some(Linux), Some(Windows), Some(MacOs)]
    );
    // A key an entry lacks, or one that holds a map, stays unresolved for that entry.
    let partial = Some(
        "matrix:\n  include:\n    - { platform: { runs-on: windows-latest } }\n    - { platform: { os: x } }\n    - { platform: { runs-on: { group: big } } }",
    );
    assert_eq!(
        oses(Some("${{ matrix.platform.runs-on }}"), "", partial),
        [Some(Windows), None, None]
    );
    // A compound expression stays unresolvable.
    assert_eq!(
        oses(
            Some("${{ matrix.platform.runs-on || 'ubuntu-latest' }}"),
            "",
            matrix
        ),
        [None, None, None]
    );
}

#[test]
fn an_expression_cigen_cant_resolve_is_unknown() {
    assert_eq!(oses(Some("${{ inputs.runner }}"), "", None), [None]);
    assert_eq!(oses(None, "${{ matrix.os }}", None), [None]);
    let from_json = Some("matrix: ${{ fromJSON(needs.setup.outputs.matrix) }}");
    assert_eq!(oses(None, "${{ matrix.os }}", from_json), [None]);
    // A matrix that doesn't set the runner leaves it as written.
    let other = Some("matrix:\n  rust: [stable, beta]");
    assert_eq!(
        oses(None, "windows-latest", other),
        [Some(Windows), Some(Windows)]
    );
}

#[test]
fn a_container_job_runs_every_matrix_entry_on_linux() {
    let three = Some("matrix:\n  rust: [stable, beta, nightly]");
    assert_eq!(oses(None, "rust:latest", three), [Some(Linux); 3]);
    assert_eq!(oses(None, "", three), [Some(Linux); 3]);
    let container = runner_oses(
        Some(&"windows-latest".into()),
        "",
        true,
        Some(&serde_yaml::from_str("matrix:\n  rust: [stable, beta]").unwrap()),
    );
    assert_eq!(container, [Some(Linux); 2]);
    assert!(oses(None, "rust:latest", Some("matrix: {}")).is_empty());
}
