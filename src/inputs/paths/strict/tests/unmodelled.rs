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
        "T=/a; read T < f; rm -rf \"$T\"",
        "T=/a; for T in $(cat l); do rm -rf \"$T\"; done",
        "T=/a; printf -v T %s \"$X\"; rm -rf \"$T\"",
        "T=/a; export T; rm -rf \"$T\"",
        "T=/a; T=$X; rm -rf \"$T\"",
        "if c; then T=/a; fi; rm -rf \"$T\"",
        "c && T=/a; rm -rf \"$T\"",
        "c || T=/a; rm -rf \"$T\"",
        "(T=/a); rm -rf \"$T\"",
        "T=/a | true; rm -rf \"$T\"",
        "T=/a & wait; rm -rf \"$T\"",
        "case x in a) T=/a;; esac; rm -rf \"$T\"",
        "while false; do T=/a; done; rm -rf \"$T\"",
        "f() { T=/a; }; rm -rf \"$T\"",
        "{ T=/a; }; rm -rf \"$T\"",
        "T=${T:-/a}; rm -rf \"$T\"",
        "T=/a; f() { read T; }; f; rm -rf \"$T\"",
        "T=/a; read -a T < f; rm -rf \"$T\"",
        "T=/a; read -ra T < f; rm -rf \"$T\"",
        "T=/a; read -raT < f; rm -rf \"$T\"",
        "T=/a; printf -vT %s \"$X\"; rm -rf \"$T\"",
        "T=/a; for T; do rm -rf \"$T\"; done",
        "T=/a; getopts ab T; rm -rf \"$T\"",
        "[ -n \"$T\" ] || T=$RUNNER_TEMP/x; rm -rf \"$T\"",
        "test -n \"$T\" || T=$RUNNER_TEMP/x; rm -rf \"$T\"",
        "if [ -z \"$T\" ]; then T=$RUNNER_TEMP/x; fi; rm -rf \"$T\"",
        "rm -rf \"$HOMEBREW_X/y\"",
        "rm -rf \"$TMPDIR_X\"",
        "BINDIR=$X make install",
        "PIP_TARGET=$X pip install foo",
        "INSTALL_PATH=$X ./install.sh",
        "OPT=$X/y make install",
        "OPT=\"$(cat f)/y\" make install",
        "MODEL_DIR=\"$(echo a)\" bin/rake annotate",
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
        "./configure --prefix=/usr/local",
        "cmake -B build -DCMAKE_INSTALL_PREFIX=/usr/local",
        "python -m venv /opt/venv",
        "find /usr -name libfoo.so",
        "jq . /etc/os-release",
        "java -jar /opt/tool.jar",
        "ldd /usr/bin/python3",
        // A literal set earlier in the step is that literal (#802).
        "echo x; T=/a; rm -rf \"$T\"",
        "cat /etc/os-release",
        "T=$RUNNER_TEMP/x.json; rm -f .cigen/x.json \"$T\"",
        "T=$RUNNER_TEMP/x\nmkdir -p \"$T\"",
        "A=$HOME/a; B=$A/b; rm -rf \"$B\"",
        "T=/a && rm -rf \"$T\"",
        "export X=/usr/local/bin; touch $X/y",
        "D=$(mktemp -d); rm -rf \"$D\"",
        "rm -rf \"$TMPDIR/x\"",
        "rm -rf \"$RUNNER_TOOL_CACHE/x\"",
        "rm -rf \"$CARGO_HOME/registry/cache\"",
        "VERSION=$(cat v) make",
        "n=$(compgen -G 'tools/skip*' | wc -l) echo \"$n\"",
        "N=`ls tools/x | wc -l` make",
        "rm -rf \"$(pip cache dir)\"",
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
        "curl -O --output-dir /usr/local/bin https://example.com/x",
        "wget -P /usr/local/bin https://example.com/x",
        "wget --directory-prefix=/usr/local/bin https://example.com/x",
        "wget -qP ~/.local/bin https://example.com/x",
        "gh release download v1 -O ~/.npmrc",
        "gh release download v1 --dir ~/.local/bin",
        "gh run download 1 -D /usr/local/x",
        "curl -o \"$HOME/.npmrc\" https://example.com/x",
        "curl -o \"${HOME}/.npmrc\" https://example.com/x",
        "git clone https://example.com/x /usr/local/src/x",
        "git clone --depth 1 https://example.com/x ~/x",
        "svn checkout https://example.com/x /opt/x",
        "oras pull example.com/x:1 -o /opt/x",
        "xxd -r -p /tmp/hex.txt /usr/local/bin/tool",
    ] {
        let why = refused(step);
        let expected = if step.starts_with("sed") || step.starts_with("xxd") {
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
        "git clone https://example.com/x vendor/x",
        "git clone https://example.com/x",
        "gh release download v1 --dir /tmp/x",
        "wget -P \"$RUNNER_TEMP\" https://example.com/x",
        "xxd -p tool hex.txt",
        "xxd -r -p hex.txt /usr/local/bin/tool",
    ] {
        let why = refused(step);
        assert!(
            !why.as_deref()
                .is_some_and(|why| why.contains("outside the project")),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn text_cigen_cant_see_into_a_system_file_counts() {
    for step in [
        "echo \"$X\" >> /etc/hosts",
        "echo \"$X db\" | sudo tee -a /etc/hosts",
        "ip=\"$(getent hosts db | cut -d' ' -f1)\"\necho \"$ip db.local\" | sudo tee -a /etc/hosts",
        "cat /tmp/x | sudo tee /etc/apt/preferences.d/pin",
        "cat /tmp/x | sudo tee -a /etc/hosts",
        "cat ../x | sudo tee -a /etc/hosts",
        "printf '%s\\n' \"$X\" > /etc/hosts",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.starts_with("a write of text")),
            "{step}: {why:?}"
        );
    }
    for step in [
        "echo '127.0.0.1 db.local' | sudo tee -a /etc/hosts",
        "echo \"127.0.0.1 db.local\" >> /etc/hosts",
        "cat ci/hosts | sudo tee -a /etc/hosts",
        "cat ci/hosts >> /etc/hosts",
        "printf 'Package: *\\nPin: origin x\\n' | sudo tee /etc/apt/preferences.d/pin",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn project_text_counts_as_seen_only_when_it_is_the_files_alone() {
    // #602's third review: stdin beside the files, a file the job rewrote, a redirection that reads.
    for step in [
        "echo \"$X\" | cat ci/hosts - >> /etc/hosts",
        "echo \"$X\" | cat ci/hosts - | sudo tee -a /etc/hosts",
        "echo \"$X\" | cat - ci/hosts >> /etc/hosts",
        "echo \"$X\" | cat ci/hosts -- - >> /etc/hosts",
        "curl -s https://example.com/h | cat ci/hosts - >> /etc/hosts",
        "echo \"$X\" | cat ci/hosts - > /etc/apt/preferences.d/pin",
        "cat ci/hosts /dev/stdin >> /etc/hosts",
        "echo \"$X\" | cat ci/hosts >> /etc/hosts",
        "cat ci/hosts < \"$X\" >> /etc/hosts",
        "curl -sSLo ci/hosts https://example.com/h\ncat ci/hosts >> /etc/hosts",
        "curl -sSL https://example.com/h > ci/hosts\ncat ci/hosts | sudo tee -a /etc/hosts",
        "echo \"$X\" > ci/hosts\ncat ci/hosts >> /etc/hosts",
        "cat ci/hosts | tee -a /etc/hosts < \"$X\"",
        "cat ci/hosts | sudo tee -a /etc/hosts 0< /tmp/x",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
    for step in [
        "cat ci/hosts | sudo tee -a /etc/hosts > /dev/null",
        "cat -- ci/hosts >> /etc/hosts",
        "cat ci/hosts ci/more-hosts >> /etc/hosts",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn project_text_counts_as_seen_only_after_commands_whose_writes_cigen_models() {
    // #602's fourth review: a writer cigen doesn't model may have filled `ci/hosts`.
    for first in [
        "aws s3 sync s3://b/ ci/",
        "rclone copy r:b ci",
        "gh run download -n hosts -D ci",
        "gh release download v1 -p hosts -D ci",
        "gh release download v1 -p hosts -O ci/hosts",
        "azcopy copy https://example.com/hosts ci/hosts",
        "oras pull example.com/hosts:1 -o ci",
        "sudo make hosts",
        "curl -sSL https://example.com/h",
    ] {
        let step = format!("{first}\ncat ci/hosts | sudo tee -a /etc/hosts");
        assert!(refused(&step).is_some(), "{step}");
    }
    // A redirection that replaces `tee`'s input replaces the pipe; `cat`'s standard error
    // doesn't change what goes down it.
    for step in [
        "cat ci/hosts | sudo tee -a /etc/hosts <&3",
        "cat ci/hosts | sudo tee -a /etc/hosts 0<&3",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
    for step in [
        "echo ready\nmkdir -p ci\ncat ci/hosts | sudo tee -a /etc/hosts",
        "cat ci/hosts 2>/dev/null | sudo tee -a /etc/hosts",
        "cat ci/hosts 2>&1 | sudo tee -a /etc/hosts",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_data_file_counts_as_harmless_only_directly_in_the_home_directory() {
    for step in [
        "curl -sSLo ~/.local/lib/python3.12/site-packages/x-1.dist-info/entry_points.txt https://example.com/e",
        "curl -sSLo /usr/local/share/x/list.txt https://example.com/l",
        "echo \"$X\" > /usr/local/share/x/list.txt",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
    for step in ["echo hi > ~/test.log", "make test > \"$HOME/test.log\""] {
        assert_eq!(refused(step), None, "{step}");
    }
}
