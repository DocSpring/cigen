use super::*;

const MINIMAL: &str =
    "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n    - run: echo hi\n";

#[test]
fn parses_a_minimal_workflow() {
    let workflow = parse(MINIMAL).unwrap();
    assert_eq!(workflow.jobs["a"].steps[0].display_name(), "Run echo hi");
}

#[test]
fn rejects_unknown_keys() {
    let text = MINIMAL.replace("    steps:", "    enviroment: x\n    steps:");
    let error = format!("{:#}", parse(&text).unwrap_err());
    assert!(error.contains("unknown job key `enviroment`"), "{error}");
}

#[test]
fn rejects_a_container_image_as_a_runner() {
    let text = MINIMAL.replace("ubuntu-latest", "ubuntu:latest");
    assert!(format!("{:#}", parse(&text).unwrap_err()).contains("container image"));
}

/// `runner.arch` follows GitHub's hosted labels: `-arm` labels and macOS from 14 on are
/// `ARM64`; a self-hosted runner's `ARM64` label counts too.
#[test]
fn a_runner_label_names_its_architecture() {
    for (label, arch) in [
        ("ubuntu-latest", "X64"),
        ("ubuntu-24.04", "X64"),
        ("ubuntu-24.04-arm", "ARM64"),
        ("windows-11-arm", "ARM64"),
        ("windows-latest", "X64"),
        ("macos-13", "X64"),
        ("macos-15-large", "X64"),
        ("macos-14", "ARM64"),
        ("macos-latest", "ARM64"),
        ("macos-15-intel", "X64"),
        ("macos-26-intel", "X64"),
        ("xcode-27", "ARM64"),
        ("xcode-27-xlarge", "ARM64"),
        ("[self-hosted, linux, ARM64]", "ARM64"),
        ("[self-hosted, linux, x64]", "X64"),
    ] {
        let text = MINIMAL.replace("ubuntu-latest", label);
        assert_eq!(
            parse(&text).unwrap().jobs["a"].runner_arch(),
            arch,
            "{label}"
        );
    }
}

#[test]
fn runs_on_takes_one_label_or_a_list() {
    let workflow = parse(MINIMAL).unwrap();
    assert_eq!(workflow.jobs["a"].runs_on, ["ubuntu-latest"]);
    let text = MINIMAL.replace("ubuntu-latest", "[self-hosted, linux]");
    let job = &parse(&text).unwrap().jobs["a"];
    assert_eq!(job.runs_on, ["self-hosted", "linux"]);
    assert_eq!(job.runner_os(), "Linux");
    let text = MINIMAL.replace("ubuntu-latest", "[self-hosted, Windows]");
    assert_eq!(parse(&text).unwrap().jobs["a"].runner_os(), "Windows");
    let text = MINIMAL.replace("ubuntu-latest", "xcode-27");
    assert_eq!(parse(&text).unwrap().jobs["a"].runner_os(), "macOS");
    for bad in ["[]", "[self-hosted, 'ubuntu:24.04']"] {
        let text = MINIMAL.replace("ubuntu-latest", bad);
        assert!(parse(&text).is_err(), "{bad}");
    }
}

#[test]
fn checks_timeout_minutes() {
    for (value, accepted) in [
        ("30", true),
        ("1.5", true),
        ("'${{ inputs.minutes }}'", true),
        ("banana", false),
        ("0", false),
        ("-5", false),
        ("[1]", false),
    ] {
        let text = MINIMAL.replace(
            "    steps:",
            &format!("    timeout-minutes: {value}\n    steps:"),
        );
        assert_eq!(parse(&text).is_ok(), accepted, "timeout-minutes: {value}");
        let text = MINIMAL.replace(
            "    - run: echo hi",
            &format!("    - run: echo hi\n      timeout-minutes: {value}"),
        );
        assert_eq!(
            parse(&text).is_ok(),
            accepted,
            "step timeout-minutes: {value}"
        );
    }
}

#[test]
fn rejects_needs_on_a_missing_job() {
    let text = MINIMAL.replace("    steps:", "    needs: [b]\n    steps:");
    assert!(format!("{:#}", parse(&text).unwrap_err()).contains("doesn't exist"));
}
