//! `docker push` and `docker image push` take an image reference, so a quoted value cigen can't
//! see may stand as their argument. None of their options names a file or a directory. Every other
//! docker command stays refused with such a value: `run`, `exec` and `cp` take a working directory
//! or a path, and `tag` would give an image cigen can't see a literal name a later step reads.

use super::{moves, refused};

#[test]
fn an_image_reference_cigen_cant_see_is_read_by_push() {
    for text in [
        "docker push \"$CIGEN_IMAGE\"",
        "docker build -t \"$IMG\" docker/ci && docker push \"$IMG\"",
        "docker push --quiet \"$IMG\"",
        "docker image push \"$IMG\"",
    ] {
        let text = format!("cd a; {text}");
        assert_eq!(refused(&text), None, "{text}: {:?}", moves(&text));
    }
}

#[test]
fn every_other_use_of_such_a_value_is_still_refused() {
    for text in [
        "docker run -w \"$X\" img",
        "docker run \"$IMAGE\"",
        "docker exec -w \"$X\" box ls",
        "docker cp \"$SRC\" box:/x",
        // The tag gives the image cigen can't see a literal name that `run` reads.
        "docker pull \"$IMG\" && docker tag \"$IMG\" app:test && docker run --rm app:test make test",
        "docker tag \"$X\" localimg",
        "docker image tag \"$SRC\" \"$DST\"",
        "podman push \"$IMG\"",
        "podman push --digestfile \"$F\" img",
        // Unquoted, it splits into words cigen can't see.
        "docker push $IMG",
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
