//! Every way a compose file gives its services project files (#632, #650's review): merge keys,
//! `run`'s own mounts, a local bind volume, compose inside `sh -c` and `$( )`, `nerdctl
//! compose`, a Windows drive, a project in a subfolder, `watch`, builds and global options. Each
//! edit of a file a service gets must change the job's hash or leave it unhashable, never leave
//! it the same. What compose reads from its environment is in `compose_env.rs`.

mod support;

use support::compose_routes::{MOUNTS_CI, changed, service, steps, unhashable};

#[test]
fn merge_keys_are_applied() {
    let base = "x-c: &c\n  image: alpine\n  volumes: [./ci:/w]\nx-d: &d\n  init: true\n";
    for merged in ["<<: *c", "<<: [*c, *d]"] {
        let compose = format!("{base}services:\n  t:\n    {merged}\n");
        let files = [("compose.yaml", compose.as_str())];
        changed(&steps(&["docker compose up"]), &files, "ci/test.sh");
    }
}

#[test]
fn runs_own_mounts_are_read() {
    let compose = service("");
    let files = [("compose.yaml", compose.as_str())];
    for command in [
        "docker compose run --rm -v ./ci:/w t sh /w/test.sh",
        "docker compose run --volume=./ci:/w t",
    ] {
        changed(&steps(&[command]), &files, "ci/test.sh");
    }
}

#[test]
fn a_local_bind_volume_is_a_mount() {
    let rbind = service("    volumes: [src:/w]\n")
        + "volumes:\n  src:\n    driver_opts: { type: none, o: 'ro,rbind', device: ./ci }\n";
    changed(
        &steps(&["docker compose up"]),
        &[("compose.yaml", rbind.as_str())],
        "ci/test.sh",
    );
    let compose = service("    volumes: [src:/w]\n")
        + "volumes:\n  src:\n    driver: local\n    driver_opts: { type: none, o: bind, device: ./ci }\n";
    changed(
        &steps(&["docker compose up"]),
        &[("compose.yaml", compose.as_str())],
        "ci/test.sh",
    );
    let variable = service("    volumes: [src:/w]\n")
        + "volumes:\n  src:\n    driver_opts: { type: none, o: bind, device: '${PWD}/ci' }\n";
    unhashable(
        &steps(&["docker compose up"]),
        &[("compose.yaml", variable.as_str())],
    );
}

#[test]
fn compose_inside_a_substitution_or_a_shells_command_is_read() {
    let compose = service(MOUNTS_CI);
    let files = [("compose.yaml", compose.as_str())];
    for command in [
        "X=$(docker compose run --rm t)",
        r#"sh -c "docker compose up""#,
        "bash -c 'docker compose up'",
    ] {
        changed(&steps(&[command]), &files, "ci/test.sh");
    }
}

#[test]
fn nerdctl_compose_watch_and_builds_are_read() {
    let compose = service(MOUNTS_CI);
    let files = [("compose.yaml", compose.as_str())];
    for command in ["nerdctl compose up", "docker compose watch"] {
        changed(&steps(&[command]), &files, "ci/test.sh");
    }
    // A build's context and Dockerfile, which the compose file names.
    let built = "services:\n  t:\n    build:\n      context: ci\n      dockerfile: Dockerfile\n";
    let files = [("compose.yaml", built), ("ci/Dockerfile", "FROM alpine\n")];
    for command in ["docker compose up --build", "docker compose build"] {
        changed(&steps(&[command]), &files, "ci/test.sh");
        changed(&steps(&[command]), &files, "ci/Dockerfile");
    }
}

#[test]
fn a_windows_drive_is_never_left_out() {
    let compose = service("    volumes:\n      - 'D:\\a\\r\\r:/w'\n");
    unhashable(
        &steps(&["docker compose up"]),
        &[("compose.yaml", compose.as_str())],
    );
}

#[test]
fn a_project_in_a_subfolder_is_read() {
    let compose = service(MOUNTS_CI);
    let files = [
        ("app/compose.yaml", compose.as_str()),
        ("app/ci/test.sh", "echo a\n"),
    ];
    changed(
        &steps(&["cd app && docker compose up"]),
        &files,
        "app/ci/test.sh",
    );
    let working =
        "        steps:\n          - run: docker compose up\n            working-directory: app\n";
    changed(working, &files, "app/ci/test.sh");
}

#[test]
fn an_unknown_global_option_before_compose_always_runs() {
    let compose = service(MOUNTS_CI);
    let files = [("compose.yaml", compose.as_str())];
    for command in [
        "docker --weird x compose up",
        "nerdctl --weird x compose up",
    ] {
        unhashable(&steps(&[command]), &files);
    }
    // A short option's value after `=` is read.
    changed(
        &steps(&["docker -H=unix:///d.sock compose -p=ci up"]),
        &files,
        "ci/test.sh",
    );
}

#[test]
fn a_variable_in_a_volumes_driver_or_options_always_runs() {
    for volume in [
        "driver: ${DRV:-local}\n    driver_opts: { type: none, o: bind, device: ./ci }",
        "driver_opts: { type: none, o: '${O:-bind}', device: ./ci }",
    ] {
        let compose =
            service("    volumes: [src:/w]\n") + &format!("volumes:\n  src:\n    {volume}\n");
        unhashable(
            &steps(&["docker compose up"]),
            &[("compose.yaml", compose.as_str())],
        );
    }
}
