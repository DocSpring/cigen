//! `docker push|pull|tag` and their `docker image` forms take image references, so a quoted
//! value cigen can't see may stand among their arguments. `run`, `exec` and `cp` take a working
//! directory or a path, and stay refused. None of push, pull and tag's options names a file or a
//! directory, so a quoted value that turns out to be an option is harmless too.

use super::{moves, refused};

#[test]
fn an_image_reference_cigen_cant_see_is_read() {
    for text in [
        "docker push \"$CIGEN_IMAGE\"",
        "docker build -t \"$IMG\" docker/ci && docker push \"$IMG\"",
        "docker pull \"$BASE\"",
        "docker tag \"$SRC\" \"$DST\"",
        "docker tag \"img:$GITHUB_SHA\" \"img:latest\"",
        "docker image push \"$IMG\"",
        "docker image tag \"$SRC\" \"$DST\"",
        "podman push \"$IMG\"",
    ] {
        let text = format!("cd a; {text}");
        assert_eq!(refused(&text), None, "{text}: {:?}", moves(&text));
    }
}

#[test]
fn a_program_that_takes_a_directory_or_path_is_still_refused() {
    for text in [
        "docker run -w \"$X\" img",
        "docker run \"$IMAGE\"",
        "docker exec -w \"$X\" box ls",
        "docker cp \"$SRC\" box:/x",
        // Unquoted, it splits into words cigen can't see.
        "docker push $IMG",
        "docker tag \"$SRC\" $DST",
        "docker $SUB \"$IMG\"",
    ] {
        let text = format!("cd a; {text}");
        assert!(
            refused(&text).is_some(),
            "{text} was read: {:?}",
            moves(&text)
        );
    }
}
