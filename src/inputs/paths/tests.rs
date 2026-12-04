use super::*;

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
}

#[test]
fn places_directories() {
    let inside = |dir: &str| Place::Inside(dir.to_string());
    assert_eq!(directory("", "tools"), inside("tools"));
    assert_eq!(directory("tools/sub", ".."), inside("tools"));
    assert_eq!(directory("tools", ".."), inside(""));
    assert_eq!(directory("", "."), inside(""));
    assert_eq!(
        directory("", "${{ github.workspace }}/tools"),
        inside("tools")
    );
    assert_eq!(directory("", "${{github.workspace}}"), inside(""));
    assert_eq!(directory("", "$GITHUB_WORKSPACE/tools"), inside("tools"));
    assert_eq!(
        directory("", "\"${GITHUB_WORKSPACE}/tools\""),
        inside("tools")
    );
    assert_eq!(directory("", "~/project/tools"), inside("tools"));
    for outside in [
        "~/x",
        "~/projects/x",
        "~",
        "/opt/x",
        "../outside",
        "$HOME",
        "${HOME}/x",
        "$RUNNER_TEMP/x",
    ] {
        assert_eq!(directory("", outside), Place::Outside, "{outside}");
    }
    for unknown in ["${{ matrix.dir }}", "$DIR", "$HOMEDIR", "$(dirname $0)"] {
        assert_eq!(directory("", unknown), Place::Unknown, "{unknown}");
    }
}

#[test]
fn finds_cd_targets() {
    assert_eq!(
        cd_targets("cd tools && sh check.sh; pushd ./web/app"),
        ["tools", "./web/app"]
    );
    assert_eq!(cd_targets("cd -P a && cd -L -- b"), ["a", "b"]);
    assert_eq!(cd_targets("cd - && cd\nls"), ["~"]);
    assert_eq!(cd_targets("(cd \"a b\")"), ["a"]);
    assert_eq!(
        cd_targets("cd \"$(git rev-parse --show-toplevel)\" && cd \"$(git log)\""),
        [".", "$(git"]
    );
}
