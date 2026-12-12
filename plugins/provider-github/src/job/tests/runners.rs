//! Which runners can take the cigen the `cigen_install` job builds: the same OS and
//! architecture, a matrix's entries each checked, and a runner cigen can't resolve refused.

use super::*;

/// A job in `cigen_install: job` mode, with `extra` keys (YAML strings) and maybe inputs.
fn job_mode_job(id: &str, image: &str, extra: &[(&str, &str)], inputs: bool) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        image: image.into(),
        extra: extra
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        source_files: if inputs {
            vec!["src/**".into()]
        } else {
            vec![]
        },
        skip_flow: inputs,
        skip_mode: "in_job".into(),
        ..Default::default()
    }
}

/// The workflow for `job` beside a Linux install job, or the generate error.
fn with_linux_builder(job: JobDefinition) -> Result<Mapping, String> {
    let builder = job_mode_job("build_cigen", "rust:latest", &[], false);
    let commands = Default::default();
    let context = job_mode_context(&commands);
    build_jobs_mapping(&[builder, job], &context, "cigen_gate".into()).map_err(|e| e.to_string())
}

const OS_MATRIX: (&str, &str) = ("strategy", "matrix:\n  os: [ubuntu-latest, windows-latest]");

/// A GitHub matrix whose entries pick the runner: the Windows entry can't run the Linux build,
/// so the job takes no cigen without inputs, and is an error with them.
#[test]
fn a_matrix_runner_with_a_windows_entry_takes_no_linux_cigen() {
    for image_or_runs_on in [("${{ matrix.os }}", None), ("", Some("${{ matrix.os }}"))] {
        let (image, runs_on) = image_or_runs_on;
        let mut extra = vec![OS_MATRIX];
        if let Some(runs_on) = runs_on {
            extra.push(("runs-on", runs_on));
        }
        let mapping = with_linux_builder(job_mode_job("cross", image, &extra, false)).unwrap();
        let job = mapping.get("cross").and_then(Value::as_mapping).unwrap();
        assert!(job.get("needs").is_none(), "{job:?}");
        assert!(!has_step(job, "Download cigen binary"), "{job:?}");

        let error = with_linux_builder(job_mode_job("cross", image, &extra, true)).unwrap_err();
        assert!(
            error.contains("job 'cross' runs on Windows and checks its inputs"),
            "{error}"
        );
    }
}

/// A runner cigen can't resolve takes the install job's build when the job states its platform
/// (`runner_platform`) and that platform can run the build; a stated platform that can't is
/// still an error.
#[test]
fn a_stated_platform_lets_an_expression_runner_take_the_build() {
    let runner = [(
        "runs-on",
        "${{ fromJSON(vars.RUNNER || '\"ubuntu-latest\"') }}",
    )];
    let stated = |platform: &str| JobDefinition {
        runner_platform: platform.into(),
        ..job_mode_job("deploy", "", &runner, true)
    };
    let mapping = with_linux_builder(stated("linux-x64")).unwrap();
    let job = mapping.get("deploy").and_then(Value::as_mapping).unwrap();
    assert!(has_step(job, "Download cigen binary"), "{job:?}");

    let error = with_linux_builder(stated("macos-arm64")).unwrap_err();
    assert!(
        error.contains("job 'deploy' runs on macOS and checks its inputs"),
        "{error}"
    );
}

/// A runner cigen can't resolve might be Windows: with inputs it's an error saying how to fix it.
/// A runner group without labels whose name is an expression is one too.
#[test]
fn a_runner_cigen_cant_resolve_with_inputs_is_an_error() {
    for runs_on in ["${{ inputs.runner }}", "{group: '${{ vars.GROUP }}'}"] {
        let runner = [("runs-on", runs_on)];
        let error = with_linux_builder(job_mode_job("deploy", "", &runner, true)).unwrap_err();
        assert!(
            error.contains(
                "job 'deploy' checks its inputs, but its runner is an expression or a runner group cigen can't resolve"
            ),
            "{runs_on}: {error}"
        );
        assert!(error.contains("Give it a runner label"), "{error}");
        assert!(error.contains("`runner_platform`"), "{error}");
        let mapping = with_linux_builder(job_mode_job("deploy", "", &runner, false)).unwrap();
        let job = mapping.get("deploy").and_then(Value::as_mapping).unwrap();
        assert!(
            !has_step(job, "Download cigen binary"),
            "{runs_on}: {job:?}"
        );
    }
}

/// macOS can't run a Linux build either.
#[test]
fn a_macos_job_with_inputs_cannot_take_linux_cigen() {
    let error = with_linux_builder(job_mode_job("mac", "macos-15", &[], true)).unwrap_err();
    assert!(
        error.contains("job 'mac' runs on macOS and checks its inputs, but the `cigen_install` job 'build_cigen' builds cigen on Linux"),
        "{error}"
    );
}

/// The error names the job the config has (whose `inputs` to remove), not a matrix instance.
#[test]
fn the_error_names_the_config_job() {
    let mut instance = job_mode_job("cgmatrix-windows-latest", "windows-latest", &[], true);
    instance.config_id = "cgmatrix".into();
    let error = with_linux_builder(instance).unwrap_err();
    assert!(error.contains("job 'cgmatrix' runs on Windows"), "{error}");
}

/// A self-hosted runner with only custom labels counts as Linux. A runner group without labels
/// names no OS (it can hold Windows runners), so a job on one that checks its inputs is refused,
/// as on an expression runner.
#[test]
fn a_runner_group_without_labels_takes_no_cigen() {
    let job = job_mode_job("big", "", &[("runs-on", "{group: big}")], true);
    let error = with_linux_builder(job).unwrap_err();
    assert!(
        error.contains("its runner is an expression or a runner group cigen can't resolve"),
        "{error}"
    );
    let job = job_mode_job("big", "", &[("runs-on", "[self-hosted, gpu]")], true);
    let mapping = with_linux_builder(job).unwrap();
    let job = mapping.get("big").and_then(Value::as_mapping).unwrap();
    assert!(has_step(job, "Download cigen binary"), "{job:?}");
}

/// The workflow for `job` beside the install job `builder`, or the generate error.
fn with_builder(builder: JobDefinition, job: JobDefinition) -> Result<Mapping, String> {
    let commands = Default::default();
    let context = job_mode_context(&commands);
    build_jobs_mapping(&[builder, job], &context, "cigen_gate".into()).map_err(|e| e.to_string())
}

/// When cigen can't tell which platform the install job builds on (an expression for its
/// runner, or a matrix over several OSes), only a Linux job may check its inputs with that build.
#[test]
fn an_install_job_on_a_platform_cigen_cant_tell_serves_only_linux_jobs() {
    let builders = [
        job_mode_job(
            "build_cigen",
            "",
            &[("runs-on", "${{ vars.BUILDER }}")],
            false,
        ),
        job_mode_job("build_cigen", "${{ matrix.os }}", &[OS_MATRIX], false),
    ];
    for builder in builders {
        let windows = job_mode_job("win", "windows-latest", &[], true);
        let error = with_builder(builder.clone(), windows).unwrap_err();
        assert!(
            error.contains("job 'win' runs on Windows and checks its inputs, but cigen can't tell which platform the `cigen_install` job 'build_cigen' builds cigen on"),
            "{error}"
        );
        let unknown = job_mode_job("deploy", "", &[("runs-on", "${{ inputs.runner }}")], true);
        assert!(with_builder(builder.clone(), unknown).is_err());

        let linux = job_mode_job("lint", "ubuntu-latest", &[], true);
        let mapping = with_builder(builder, linux).unwrap();
        let lint = mapping.get("lint").and_then(Value::as_mapping).unwrap();
        assert!(has_step(lint, "Download cigen binary"), "{lint:?}");
    }
}

/// An Arm runner can't run an x64 build, or the other way round; a runner whose labels don't
/// name its architecture counts as able to.
#[test]
fn a_job_on_another_architecture_cannot_take_the_build() {
    let error = with_linux_builder(job_mode_job("arm", "ubuntu-24.04-arm", &[], true)).unwrap_err();
    assert!(
        error.contains("job 'arm' runs on Linux Arm64 and checks its inputs, but the `cigen_install` job 'build_cigen' builds cigen on Linux x64"),
        "{error}"
    );
    let mac_builder = job_mode_job("build_cigen", "macos-15", &[], false);
    let intel = job_mode_job("intel", "macos-13", &[], true);
    let error = with_builder(mac_builder.clone(), intel).unwrap_err();
    assert!(error.contains("runs on macOS x64"), "{error}");
    assert!(with_builder(mac_builder, job_mode_job("mac", "macos-latest", &[], true)).is_ok());

    let self_hosted = job_mode_job("own", "", &[("runs-on", "[self-hosted, linux]")], true);
    assert!(with_linux_builder(self_hosted).is_ok());
}

/// An include that matches a Windows entry only partly adds its other keys and leaves the
/// runner as it is (GitHub's `MatrixBuilder`), so the run stays on Windows: with inputs it can't
/// take the Linux build.
#[test]
fn a_partly_matching_include_keeps_a_windows_runner() {
    let strategy = (
        "strategy",
        "matrix:\n  runner: [[self-hosted, windows]]\n  include: [{ runner: [self-hosted], extra: x }]",
    );
    let extra = [strategy, ("runs-on", "${{ matrix.runner }}")];
    let error = with_linux_builder(job_mode_job("cross", "", &extra, true)).unwrap_err();
    assert!(
        error.contains("job 'cross' runs on Windows and checks its inputs"),
        "{error}"
    );
}

/// Two includes adding the runner key in different case: the later value wins under the first
/// key, as GitHub keeps it, so the job runs on Windows and can't take the Linux build.
#[test]
fn an_include_key_in_another_case_keeps_the_later_runner() {
    let strategy = (
        "strategy",
        "matrix:\n  os: [a]\n  include: [{ R: ubuntu-latest }, { r: windows-latest }]",
    );
    let extra = [strategy, ("runs-on", "${{ matrix.R }}")];
    let error = with_linux_builder(job_mode_job("cross", "", &extra, true)).unwrap_err();
    assert!(
        error.contains("job 'cross' runs on Windows and checks its inputs"),
        "{error}"
    );
}
