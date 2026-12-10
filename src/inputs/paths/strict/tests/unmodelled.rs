//! #564: writes whose path cigen can't see (`unmodelled`).

use super::refused;

#[test]
fn a_path_cigen_cant_see_counts() {
    for step in [
        "touch \"$OUT\"",
        "mkdir -p \"$X\"",
        "rm -rf \"$X\"",
        "rm -rf build/$X",
        "touch \"$(cat f)\"",
        "rm -rf ~/.cache/*",
        "touch ~/.local/bin/*",
        "rm -rf $HOME/.cache/$X",
        "DESTDIR=$X make install",
        "GOBIN=\"$X\" go install ./cmd",
        "CARGO_INSTALL_ROOT=$X cargo install --path .",
        "touch $PWD/../$X",
        "T=$Y; rm -f \"$T\"",
        "T=/a; T=$(cat f); rm -f \"$T\"",
        "T=/a; rm -f \"$TT\"",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref().is_some_and(|why| why.contains("can't see")),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn a_literal_path_counts_as_none() {
    for step in [
        "touch /etc/y",
        "chmod +x ~/.local/bin/x",
        "mkdir -m 700 -p ~/.ssh",
        "chmod 600 ~/.ssh/id_rsa",
        "sudo rm -rf /usr/share/dotnet /opt/ghc",
        "rm -rf build/*",
        "mkdir -p \"$HOME/.pki/nssdb\"",
        "touch $GITHUB_WORKSPACE/../y",
        "touch \"$RUNNER_TEMP/x\"",
        "MODEL_DIR=\"$(echo a)\" bin/rake annotate",
        "./configure --prefix=/usr/local",
        "cmake -B build -DCMAKE_INSTALL_PREFIX=/usr/local",
        "python -m venv /opt/venv",
        "find /usr -name libfoo.so",
        "jq . /etc/os-release",
        "java -jar /opt/tool.jar",
        "ldd /usr/bin/python3",
        "cat /etc/os-release",
        "T=$RUNNER_TEMP/x.json; rm -f .cigen/x.json \"$T\"",
        "D=/opt/x; mkdir -p \"${D}/y\"",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_download_to_or_an_edit_of_a_file_outside_the_project_counts() {
    for step in [
        "curl -sSLo ~/.npmrc https://example.com/x",
        "curl --output /etc/apt/apt.conf.d/99x https://example.com/x",
        "wget -qO /etc/apt/apt.conf.d/99x https://example.com/x",
        "sed -i s/a/b/ /etc/apt/apt.conf.d/99x",
        "sed -i -e s/a/b/ ~/.gitconfig",
    ] {
        let why = refused(step);
        let expected = if step.starts_with("sed") {
            "an in-place edit"
        } else {
            "a download to"
        };
        assert!(
            why.as_deref().is_some_and(|why| why.starts_with(expected)),
            "{step}: {why:?}"
        );
    }
    for step in [
        "curl -sSLo /tmp/x.tgz https://example.com/x",
        "curl -o /dev/null https://example.com/x",
        "sed -i s/a/b/ Cargo.toml",
        "sed -n 1p /etc/os-release",
    ] {
        let why = refused(step);
        assert!(
            !why.as_deref()
                .is_some_and(|why| why.contains("outside the project")),
            "{step}: {why:?}"
        );
    }
}
