use super::place::{Place, place};
use super::{Mount, mounts};
use crate::inputs::paths::{ROOT, Rules, shell_tokens};

/// The mount sources of `script`'s containers, as written.
fn read(script: &str) -> Vec<Mount> {
    mounts(&shell_tokens(script, false))
}

fn sources(sources: &[&str]) -> Vec<Mount> {
    sources
        .iter()
        .map(|source| Mount::Source(source.to_string()))
        .collect()
}

#[test]
fn a_bind_mount_written_any_way_is_read() {
    for (script, source) in [
        ("docker run -v ./app:/w img", "./app"),
        ("docker run --volume ./app:/w:ro img", "./app"),
        ("docker run --volume=./app:/w img", "./app"),
        ("docker run -v=./app:/w img", "./app"),
        ("docker run -v./app:/w img", "./app"),
        ("docker run -itv ./app:/w img", "./app"),
        (
            "docker run --mount type=bind,source=./app,target=/w img",
            "./app",
        ),
        ("docker run --mount=type=bind,src=./app,dst=/w img", "./app"),
        ("docker run -v \"$PWD/app:/w\" img", "$PWD/app"),
        ("podman run -v .:/w:Z img", "."),
        ("docker container run -v ./app:/w img", "./app"),
        ("docker create -v ./app:/w img", "./app"),
        ("sudo -E docker --context ci run -v ./app:/w img", "./app"),
        (
            "docker run -e A=1 --name box -w /w -v ./app:/w img",
            "./app",
        ),
        // `-e`'s value can't be an option, so it doesn't swallow the `-v` after it.
        ("docker run -e -v ./app:/w img", "./app"),
        ("docker run -v ~/project:/w img", "~/project"),
        ("docker run -v /:/host img", "/"),
    ] {
        assert_eq!(read(script), sources(&[source]), "{script}");
    }
    assert_eq!(
        read(&format!("docker run -v \"{ROOT}/app:/w\" img")),
        sources(&[&format!("{ROOT}/app")])
    );
}

#[test]
fn what_holds_nothing_of_the_commit_is_left_out() {
    for script in [
        "docker run img sh -c 'make test'",
        "docker run -v cargo-cache:/usr/local/cargo img",
        // A source with no `/` is a named volume, as Docker reads it.
        "docker run -v app:/w img",
        "docker run -v /data img",
        "docker run --mount type=volume,source=cache,target=/c img",
        "docker run --mount type=tmpfs,target=/c img",
        "docker build -v ./app:/w .",
        "docker exec -it box sh",
        // After the image, `-v` is the container's own command's.
        "docker run --rm rust:latest cargo test -v",
        "docker run --rm alpine ls -lv",
        "docker run --rm alpine ls -v ./app:/w",
        "docker run --rm -- alpine -v ./app:/w",
    ] {
        assert_eq!(read(script), [], "{script}");
    }
}

#[test]
fn a_mount_cigen_cant_read_is_unreadable() {
    for script in [
        "docker run --volumes-from builder img",
        "docker run --mount type=bind,target=/w img",
        "docker run -v",
    ] {
        assert!(
            matches!(read(script).as_slice(), [Mount::Unreadable(_)]),
            "{script}: {:?}",
            read(script)
        );
    }
}

#[test]
fn each_command_of_a_script_is_read() {
    assert_eq!(
        read("docker pull img && docker run -v ./a:/w img; docker run -v ./b:/w img"),
        sources(&["./a", "./b"])
    );
}

fn github() -> Rules {
    Rules::new(None)
}

fn circleci() -> Rules {
    Rules::new(Some("~/project"))
}

fn project(path: &str) -> Place {
    Place::Project(path.to_string())
}

#[test]
fn a_project_source_is_placed() {
    let rules = github();
    for (source, placed) in [
        ("./app", "./app"),
        ("app/sub", "app/sub"),
        (".", "."),
        ("$PWD", "."),
        ("${PWD}/app", "./app"),
        ("$(pwd)/app", "./app"),
    ] {
        assert_eq!(place(source, &rules), project(placed), "{source}");
    }
    for source in ["$GITHUB_WORKSPACE", "${{ github.workspace }}/app"] {
        assert!(
            matches!(place(source, &rules), Place::Project(path) if path.starts_with(ROOT)),
            "{source}"
        );
    }
    // On CircleCI the working directory is the project, however it's spelled.
    for source in ["~/project", "/home/circleci/project", "$HOME/project/ci"] {
        assert!(
            matches!(place(source, &circleci()), Place::Project(path) if path.starts_with(ROOT)),
            "{source}"
        );
    }
}

#[test]
fn a_source_outside_the_project_is_outside() {
    let rules = github();
    for source in [
        "$RUNNER_TEMP",
        "${RUNNER_TEMP}/out",
        "${{ runner.temp }}/out",
        "/tmp/cache",
        "/var/run/docker.sock",
        "$HOME/.cargo",
        "~/.cache",
        "/home/runner/.cache",
        "/opt/tools",
    ] {
        assert_eq!(place(source, &rules), Place::Outside, "{source}");
    }
    for source in ["/tmp/cache", "/var/run/docker.sock"] {
        assert_eq!(place(source, &circleci()), Place::Outside, "{source}");
    }
}

#[test]
fn a_source_that_may_hold_the_checkout_is_unknown() {
    let rules = github();
    for source in [
        "/",
        "/home",
        "/home/runner",
        "/home/runner/work",
        "/home/runner/work/r/r",
        "/Users/me/work/r",
        "/root",
        "/root/work/r",
        "/__w/r/r",
        "/github/workspace",
        "/opt/actions-runner/_work/r/r",
        "$HOME",
        "~",
        "$HOME/work",
        "${HOME}/work/r/r",
        "$SRC",
        "$PWD_SRC",
        "${PWD}x",
        "$GITHUB_WORKSPACE_X",
    ] {
        assert!(
            matches!(place(source, &rules), Place::Unknown(_)),
            "{source}: {:?}",
            place(source, &rules)
        );
    }
    // On CircleCI any other home or absolute path may lead back to the checkout.
    for source in [
        "~",
        "~/.cache",
        "$HOME",
        "/home/circleci",
        "/opt/tools",
        "/",
    ] {
        assert!(
            matches!(place(source, &circleci()), Place::Unknown(_)),
            "{source}: {:?}",
            place(source, &circleci())
        );
    }
}

fn unknown(source: &str, rules: &Rules) {
    assert!(
        matches!(place(source, rules), Place::Unknown(_)),
        "{source}: {:?}",
        place(source, rules)
    );
}

/// A `..` from outside the project may climb back into it, whatever folder it starts from.
#[test]
fn a_climb_from_outside_the_project_is_unknown() {
    for source in [
        "/tmp/../home/runner/work/r/r",
        "/var/../home/runner",
        "~/../..",
        "$HOME/../runner/work",
        "$RUNNER_TEMP/..",
        "${{ runner.temp }}/../r",
    ] {
        unknown(source, &github());
    }
    for source in [
        "/tmp/../home/circleci/project",
        "/var/run/../../home/circleci/project",
        "/tmp/..",
    ] {
        unknown(source, &circleci());
    }
    // A climb inside the project is resolved as before.
    assert_eq!(place("./a/../b", &github()), project("./a/../b"));
}

/// On CircleCI the working directory may sit under a system folder; that folder holds it.
#[test]
fn a_folder_holding_circlecis_working_directory_is_unknown() {
    let tmp = Rules::new(Some("/tmp/project"));
    unknown("/tmp", &tmp);
    unknown("/tmp/", &tmp);
    assert!(matches!(place("/tmp/project", &tmp), Place::Project(_)));
    assert_eq!(place("/tmp/cache", &tmp), Place::Outside);
    let usr = Rules::new(Some("/usr/src/app"));
    unknown("/usr/src", &usr);
    unknown("/usr", &usr);
    assert_eq!(place("/usr/local/bin", &usr), Place::Outside);
}

/// A Windows drive holds a Windows runner's checkout.
#[test]
fn a_windows_drive_is_unknown() {
    for source in [
        r"D:\a\r\r",
        "D:/a/r/r",
        r"C:\",
        "C:",
        "/d/a/r/r",
        "/c",
        r"\\server\share",
    ] {
        unknown(source, &github());
    }
    // A one-letter folder that isn't first, and a longer first folder, are as before.
    assert_eq!(place("/tmp/d/x", &github()), Place::Outside);
    assert_eq!(place("/data", &github()), Place::Outside);
}

/// A Windows drive's colon is part of a `-v` source, so the drive is placed, never read as a
/// named volume.
#[test]
fn a_drive_given_with_v_is_its_source() {
    assert_eq!(
        read(r#"docker run -v "D:\a\r\r:/w" img"#),
        sources(&[r"D:\a\r\r"])
    );
    assert_eq!(
        read("docker run -v D:/a/r/r:/w img"),
        sources(&["D:/a/r/r"])
    );
    assert_eq!(read(r#"docker run -v "C:\:/h" img"#), sources(&[r"C:\"]));
    // A one-letter named volume with no path after its colon is one still.
    assert_eq!(read("docker run -v d:data img"), Vec::new());
}
