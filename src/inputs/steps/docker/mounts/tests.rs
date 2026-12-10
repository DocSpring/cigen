use super::{Mount, mounts};
use crate::inputs::paths::{ROOT, shell_tokens};

/// The mounts of `script`, its words rooted as a step's are (`$GITHUB_WORKSPACE` is the root).
fn read(script: &str) -> Vec<Mount> {
    let tokens: Vec<String> = shell_tokens(script, false)
        .into_iter()
        .map(|token| token.replace("$GITHUB_WORKSPACE", ROOT))
        .collect();
    mounts(&tokens)
}

fn project(path: &str) -> Vec<Mount> {
    vec![Mount::Project(path.to_string())]
}

#[test]
fn a_project_folder_mounted_any_way_is_read() {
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
        ("docker run -v \"$PWD/app:/w\" img", "./app"),
        ("docker run -v \"$(pwd):/w\" img", "."),
        ("podman run -v .:/w:Z img", "."),
        ("docker container run -v ./app:/w img", "./app"),
        ("docker create -v ./app:/w img", "./app"),
        ("sudo -E docker --context ci run -v ./app:/w img", "./app"),
    ] {
        assert_eq!(read(script), project(source), "{script}");
    }
    assert_eq!(
        read("docker run -v \"$GITHUB_WORKSPACE:/w\" img"),
        project(ROOT)
    );
    assert_eq!(
        read("docker run -v \"$GITHUB_WORKSPACE/app:/w\" img"),
        project(&format!("{ROOT}/app"))
    );
}

#[test]
fn what_holds_nothing_of_the_commit_is_left_out() {
    for script in [
        "docker run img sh -c 'make test'",
        "docker run -v \"$RUNNER_TEMP:/t\" img",
        "docker run -v \"${RUNNER_TEMP}/out:/t\" img",
        "docker run -v \"${{ runner.temp }}/out:/t\" img",
        "docker run -v \"$HOME/.cargo:/c\" img",
        "docker run -v ~/.cache:/c img",
        "docker run -v /tmp/cache:/c img",
        "docker run -v /var/run/docker.sock:/var/run/docker.sock img",
        "docker run -v cargo-cache:/usr/local/cargo img",
        // A source with no `/` is a named volume, as Docker reads it.
        "docker run -v app:/w img",
        "docker run -v /data img",
        "docker run --mount type=volume,source=cache,target=/c img",
        "docker run --mount type=tmpfs,target=/c img",
        "docker build -v ./app:/w .",
        "docker exec -it box sh",
    ] {
        assert_eq!(read(script), [], "{script}");
    }
}

#[test]
fn a_mount_cigen_cant_place_is_unreadable() {
    for script in [
        "docker run -v \"$SRC:/w\" img",
        "docker run -v \"$SRC\":/w img",
        "docker run --volumes-from builder img",
        "docker run --mount type=bind,target=/w img",
        "docker run img -v",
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
        [
            Mount::Project("./a".to_string()),
            Mount::Project("./b".to_string())
        ]
    );
}
