use super::*;
use cigen::plugin::protocol::RunnerSpeedups;

fn on() -> RunnerSpeedups {
    RunnerSpeedups {
        nodiscard: true,
        git: true,
        apt: true,
        docker: true,
        docker_ram_disk: String::new(),
        docker_own: false,
    }
}

fn job(speedups: Option<RunnerSpeedups>) -> JobDefinition {
    JobDefinition {
        id: "test".into(),
        runner_speedups: speedups,
        ..Default::default()
    }
}

fn map(yaml: &str) -> Mapping {
    serde_yaml::from_str(yaml).unwrap()
}

fn steps(yaml: &str) -> Vec<Mapping> {
    serde_yaml::from_str(yaml).unwrap()
}

fn env(step: &Mapping, key: &str) -> Option<String> {
    step.get("env")?.get(key)?.as_str().map(str::to_string)
}

#[test]
fn a_linux_job_gets_one_guarded_step_that_cannot_fail_it() {
    let step = step(&job(Some(on())), &map("runs-on: ubuntu-latest"), &[])
        .unwrap()
        .unwrap();
    assert_eq!(step["if"], Value::from(CONDITION));
    assert_eq!(step["continue-on-error"], Value::from(true));
    assert_eq!(step["shell"], Value::from("bash"));
    assert_eq!(step["run"], Value::from(RUN));
    // Every speedup on, and no step uses Docker: nothing to say.
    assert!(step.get("env").is_none(), "{step:?}");
    assert!(runs_script(&[Value::Mapping(step)]));
}

#[test]
fn the_script_holds_each_setting_and_leaves_other_systems_alone() {
    // One line in each step's log, where GitHub prints the workflow's `env:`.
    assert!(!SCRIPT.contains('\n'));
    assert!(SCRIPT.starts_with("set +e; [ \"$RUNNER_OS\" = Linux ] || exit 0; "));
    for setting in [
        "remount,nodiscard /",
        "checkout.workers 0",
        "/etc/apt/apt.conf.d/99cigen",
        "parameters/metacopy",
        "\"data-root\": \"/mnt/docker-ram\"",
        // A runner with no `daemon.json` (ubuntu-24.04) starts from an empty one.
        "|| echo '{}'",
    ] {
        assert!(SCRIPT.contains(setting), "{setting}");
    }
}

#[test]
fn a_speedup_turned_off_is_named_for_the_script() {
    let speedups = RunnerSpeedups {
        nodiscard: false,
        apt: false,
        ..on()
    };
    let step = step(&job(Some(speedups)), &map("runs-on: ubuntu-latest"), &[])
        .unwrap()
        .unwrap();
    assert_eq!(
        env(&step, "CIGEN_SPEEDUPS_OFF").as_deref(),
        Some("nodiscard apt")
    );
}

#[test]
fn no_step_where_the_settings_cannot_apply() {
    let none = |job: &JobDefinition, map: &Mapping| step(job, map, &[]).unwrap().is_none();
    assert!(none(&job(None), &map("runs-on: ubuntu-latest")));
    let off = RunnerSpeedups {
        nodiscard: false,
        git: false,
        apt: false,
        docker: false,
        docker_ram_disk: String::new(),
        docker_own: false,
    };
    assert!(none(&job(Some(off)), &map("runs-on: ubuntu-latest")));
    assert!(none(
        &job(Some(on())),
        &map("runs-on: ubuntu-latest\ncontainer: node:24")
    ));
    assert!(none(&job(Some(on())), &map("runs-on: macos-15")));
    assert!(none(&job(Some(on())), &map("runs-on: [windows-latest]")));
    // A label cigen can't place may be Linux: the step's `if:` and the script decide there.
    assert!(!none(&job(Some(on())), &map("runs-on: [self-hosted, big]")));
}

#[test]
fn docker_restarts_only_in_a_job_that_uses_it_and_has_no_services() {
    let docker = |map: &Mapping, running: &[Mapping]| {
        env(
            &step(&job(Some(on())), map, running).unwrap().unwrap(),
            "CIGEN_SPEEDUPS_DOCKER",
        )
    };
    let linux = map("runs-on: ubuntu-latest");
    for uses in [
        "- run: docker build .",
        "- run: docker compose up -d",
        "- run: docker-compose up -d",
        "- uses: docker/build-push-action@v6",
    ] {
        assert_eq!(
            docker(&linux, &steps(uses)).as_deref(),
            Some("metacopy"),
            "{uses}"
        );
    }
    assert_eq!(docker(&linux, &steps("- run: echo dockerfile")), None);
    let services = map("runs-on: ubuntu-latest\nservices:\n  db:\n    image: postgres");
    assert_eq!(docker(&services, &steps("- run: docker build .")), None);

    // A job's own `docker: true` restarts Docker for a script cigen can't see into, but never
    // over its services.
    let own = RunnerSpeedups {
        docker_own: true,
        ..on()
    };
    let forced = |map: &Mapping| {
        env(
            &step(
                &job(Some(own.clone())),
                map,
                &steps("- run: ./build-images.sh"),
            )
            .unwrap()
            .unwrap(),
            "CIGEN_SPEEDUPS_DOCKER",
        )
    };
    assert_eq!(forced(&linux).as_deref(), Some("metacopy"));
    assert_eq!(forced(&services), None);
}

#[test]
fn the_ram_disk_comes_with_the_restart_and_takes_only_a_tmpfs_size() {
    let running = steps("- run: docker build .");
    let with = |size: &str| {
        let speedups = RunnerSpeedups {
            docker_ram_disk: size.into(),
            ..on()
        };
        step(
            &job(Some(speedups)),
            &map("runs-on: ubuntu-latest"),
            &running,
        )
    };
    let step = with("8g").unwrap().unwrap();
    assert_eq!(env(&step, "CIGEN_SPEEDUPS_DOCKER").as_deref(), Some("8g"));
    assert!(with("50%").is_ok());
    for bad in ["8gb", "g", "metacopy", "8g;rm -rf /", "$(id)"] {
        let error = with(bad).unwrap_err().to_string();
        assert!(error.contains("isn't a tmpfs size"), "{bad}: {error}");
    }
}
