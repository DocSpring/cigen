use super::*;

fn read(text: &str, args: &[(&str, Option<&str>)]) -> Vec<String> {
    let args = BuildArgs {
        args: (args.iter())
            .map(|(name, value)| (name.to_string(), value.map(str::to_string)))
            .collect(),
        ..Default::default()
    };
    images(text, "Dockerfile", &args)
        .into_iter()
        .map(|found| match found {
            RunImage::Reference(reference) => reference,
            RunImage::Unreadable(why) => format!("unreadable: {why}"),
        })
        .collect()
}

#[test]
fn each_from_that_names_an_image_is_read() {
    assert_eq!(read("FROM ci:latest\nRUN make\n", &[]), ["ci:latest"]);
    assert_eq!(
        read(
            "from --platform=$BUILDPLATFORM rust:1 AS build\nFROM debian:12\n",
            &[]
        ),
        ["rust:1", "debian:12"]
    );
    assert!(read("FROM scratch\n", &[]).is_empty());
}

#[test]
fn an_earlier_stage_or_its_number_isnt_an_image() {
    let text = "FROM rust:1 AS Build\nRUN cargo build\nFROM build AS test\nFROM debian:12\n\
                COPY --from=build /app /app\nCOPY --from=0 /x /x\nCOPY --from=tools:2 /t /t\n\
                RUN --mount=type=bind,from=test,target=/t true\n\
                RUN --mount=type=cache,target=/c --mount=type=bind,from=helper:1,target=/h true\n";
    assert_eq!(
        read(text, &[]),
        ["rust:1", "debian:12", "tools:2", "helper:1"]
    );
}

#[test]
fn a_global_arg_fills_in_its_default_or_the_builds_value() {
    let text = "ARG BASE=ci:latest\nARG TAG\nFROM ${BASE}\n";
    assert_eq!(read(text, &[]), ["ci:latest"]);
    assert_eq!(read(text, &[("BASE", Some("ci:v2"))]), ["ci:v2"]);
    assert_eq!(read("ARG V=3\nFROM ci:$V-slim\n", &[]), ["ci:3-slim"]);
    let unreadable = |text: &str, args: &[(&str, Option<&str>)]| {
        let found = read(text, args);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("unreadable: "), "{found:?}");
    };
    unreadable("ARG TAG\nFROM ci:${TAG}\n", &[]);
    unreadable("ARG BASE=ci\nFROM ${BASE}\n", &[("BASE", None)]);
    unreadable("FROM ${UNDECLARED}\n", &[]);
    unreadable("ARG BASE=ci\nFROM ${BASE:-other}\n", &[]);
    unreadable("ARG BASE=$OTHER\nFROM ${BASE}\n", &[]);
    // An ARG after the first FROM belongs to that stage, not to the next FROM.
    let found = read("FROM ci:1\nARG BASE=ci:2\nFROM ${BASE}\n", &[]);
    assert_eq!(found[0], "ci:1");
    assert!(found[1].starts_with("unreadable: "), "{found:?}");
    let found = read("FROM debian\nCOPY --from=$TOOLS /t /t\n", &[]);
    assert!(found[1].starts_with("unreadable: "), "{found:?}");
}

#[test]
fn continued_lines_join_and_comments_and_heredocs_are_left_out() {
    let text = "# syntax=docker/dockerfile:1\nFROM \\\n  ci:latest \\\n  AS base\n\
                # FROM commented:out\nRUN <<EOF\nFROM inside:heredoc\nEOF\nFROM debian:12\n";
    assert_eq!(
        read(text, &[]),
        ["docker/dockerfile:1", "ci:latest", "debian:12"]
    );
    let backtick = "# escape=`\nFROM `\n  ci:latest\n";
    assert_eq!(read(backtick, &[]), ["ci:latest"]);
}
