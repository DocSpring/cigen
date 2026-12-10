//! #564: writes by programs cigen doesn't model (`unmodelled`).

use super::refused;

#[test]
fn a_path_outside_the_project_counts_as_a_write() {
    for step in [
        "touch /etc/y",
        "chmod +x ~/.local/bin/x",
        "mkdir -m 700 $HOME/.config/x",
        "mkdir --mode=700 -p ~/.gnupg",
        "sudo chown me /usr/local/bin/x",
        "go build -o /usr/local/bin/x ./cmd",
        "make install DESTDIR=/opt/x",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.contains("outside the project")),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn a_path_a_program_only_reads_or_may_write_counts_as_none() {
    for step in [
        "cat /etc/os-release",
        "ls -la /usr/lib",
        "mkdir -p /tmp/out",
        "touch $RUNNER_TEMP/y",
        "rm -f ~/test.log",
        "sh ~/setup.sh",
        "dd if=/dev/zero of=img count=1",
        "sed -n 1p /etc/os-release",
        "docker run -v /src:/src image",
        "mkdir -p out && touch out/y",
        "mkdir -p ~/.ssh /usr/local/y",
        "mkdir -pv -- ~/.appstoreconnect/private_keys",
        "chmod +x tools/x.sh",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}
