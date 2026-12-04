use super::*;

fn github(base: &str, text: &str) -> Place {
    let rules = Rules::default();
    rules.directory(base, &rules.rooted(&unquote(text)))
}

fn circleci(working_directory: &str, text: &str) -> Place {
    let rules = Rules::new(Some(working_directory));
    rules.directory("", &rules.rooted(&unquote(text)))
}

fn inside(dir: &str) -> Place {
    Place::Inside(dir.to_string())
}

#[test]
fn resolves_dot_dot_inside_the_project() {
    assert_eq!(
        resolve("tools/sub", "../check.sh").as_deref(),
        Some("tools/check.sh")
    );
    assert_eq!(
        resolve("tools", "./check.sh").as_deref(),
        Some("tools/check.sh")
    );
    assert_eq!(resolve("tools", "../../outside"), None);
    assert_eq!(resolve("tools", ".."), None);
    assert_eq!(resolve("", "/etc/passwd"), None);
    assert_eq!(
        resolve("", ".\\tools\\check.ps1").as_deref(),
        Some("tools/check.ps1")
    );
    assert_eq!(
        resolve("web", &format!("{ROOT}/tools/check.sh")).as_deref(),
        Some("tools/check.sh")
    );
}

#[test]
fn places_directories_on_github() {
    assert_eq!(github("", "tools"), inside("tools"));
    assert_eq!(github("tools/sub", ".."), inside("tools"));
    assert_eq!(github("tools", ".."), inside(""));
    assert_eq!(github("", "."), inside(""));
    for workspace in [
        "${{ github.workspace }}/tools",
        "${{Github.Workspace}}/tools",
        "$GITHUB_WORKSPACE/tools",
        "\"${GITHUB_WORKSPACE}/tools\"",
        "\"$GITHUB_WORKSPACE\"/tools",
        "\"${{ github.workspace }}\"/tools",
    ] {
        assert_eq!(github("web", workspace), inside("tools"), "{workspace}");
    }
    for outside in [
        "~/x",
        "~",
        "/opt/x",
        "$HOME",
        "${HOME}/x",
        "$RUNNER_TEMP/x",
        "~/project/a",
    ] {
        assert_eq!(github("", outside), Place::Outside, "{outside}");
    }
    for unknown in [
        "${{ matrix.dir }}",
        "$DIR",
        "$HOMEDIR",
        "$(dirname $0)",
        "../outside",
        "ab*",
        "a/*/",
        "{a,b}",
        "a?",
        "[ab]",
    ] {
        assert_eq!(github("", unknown), Place::Unknown, "{unknown}");
    }
}

#[test]
fn places_directories_on_circleci() {
    for root in [
        "~/project/a",
        "$HOME/project/a",
        "\"$HOME\"/project/a",
        "/home/circleci/project/a",
    ] {
        assert_eq!(circleci("~/project", root), inside("a"), "{root}");
    }
    assert_eq!(circleci("~/repo", "~/repo/a"), inside("a"));
    assert_eq!(circleci("/home/circleci/repo", "$HOME/repo/a"), inside("a"));
    for unknown in ["~", "~/other", "$HOME", "/tmp/x", "~/projects/a"] {
        assert_eq!(circleci("~/project", unknown), Place::Unknown, "{unknown}");
    }
    assert_eq!(circleci("~/project", "$TMPDIR/x"), Place::Outside);
}

#[test]
fn splits_shell_words() {
    assert_eq!(
        shell_tokens("cd \"a b\" && sh \"$DIR\"/x.sh; echo 'it''s' $(dirname \"$0\")"),
        [
            "cd",
            "a b",
            ";",
            "sh",
            "$DIR/x.sh",
            ";",
            "echo",
            "its",
            "$(dirname \"$0\")"
        ]
    );
    assert_eq!(
        shell_tokens("(cd ${{ matrix.dir }} && make)\nls"),
        ["cd", "${{ matrix.dir }}", ";", "make", ";", "ls"]
    );
}

#[test]
fn finds_cd_targets() {
    let targets = |text: &str| cd_targets(&shell_tokens(text));
    assert_eq!(
        targets("cd tools && sh check.sh; pushd ./web/app"),
        ["tools", "./web/app"]
    );
    assert_eq!(targets("cd -P a && cd -L -- b"), ["a", "b"]);
    assert_eq!(targets("cd - && cd\nls"), ["~"]);
    assert_eq!(targets("(cd \"a b\")"), ["a b"]);
    assert_eq!(
        targets("cd \"$(git rev-parse --show-toplevel)\" && cd \"$(git log)\""),
        [ROOT, "$(git log)"]
    );
}
