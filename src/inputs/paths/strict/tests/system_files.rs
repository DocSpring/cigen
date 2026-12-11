//! #602's fifth review: every writer into a system file any text may go into
//! (`system::any_content`) passes the unseen-content check, not only redirections and `tee`.

use super::{Unreadable, moves, refused};

const UNSEEN: &str = "a write of text cigen can't see";

#[test]
fn a_download_a_remote_copy_a_link_or_an_outside_copy_into_a_system_file_counts() {
    for step in [
        // Downloads.
        "curl -sSLo /etc/hosts https://example.com/h",
        "curl -o/etc/hosts https://example.com/h",
        "curl --output=\"/etc/hosts\" https://example.com/h",
        "sudo curl --output=/etc/hosts https://example.com/h",
        "wget -O /etc/apt/preferences.d/pin https://example.com/p",
        "gh release download v1 -p hosts -O /etc/hosts",
        "aws s3 cp s3://b/hosts /etc/hosts",
        // Remote copies, and copies from outside the project.
        "scp h:/etc/hosts /etc/hosts",
        "rsync -a h:/etc/hosts /etc/hosts",
        "rsync /tmp/h /etc/hosts",
        "sudo cp /tmp/h /etc/hosts",
        "cp -t /etc/apt/preferences.d /tmp/pin",
        "install -m 644 /tmp/h /etc/hosts",
        // Links, and moves.
        "ln -sf /tmp/h /etc/hosts",
        "ln -sf ci/hosts /etc/hosts",
        "mv ci/hosts /etc/hosts",
        // An edit in place.
        "sed -i s/a/b/ /etc/hosts",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref().is_some_and(|why| why.starts_with(UNSEEN)),
            "{step}: {why:?}"
        );
    }
    // A copy of a file an earlier command wrote, or after one cigen doesn't model.
    for step in [
        "curl -sSLo ci/hosts https://example.com/h\ncp ci/hosts /etc/hosts",
        "aws s3 sync s3://b/ ci/\ncp ci/hosts /etc/hosts",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
}

#[test]
fn a_copy_of_project_files_or_a_read_of_a_system_file_is_read() {
    for step in [
        "cp ci/hosts /etc/hosts",
        "install -m 644 ci/pin /etc/apt/preferences.d/pin",
        "cat /etc/hosts",
        "grep db /etc/hosts",
        "cp /etc/hosts /tmp/hosts.bak",
        "ls -l /etc/apt/preferences.d",
    ] {
        let read = moves(step);
        assert!(
            !read.iter().any(|step| matches!(step, Unreadable(_))),
            "{step}: {read:?}"
        );
    }
}

#[test]
fn the_hosts_file_is_matched_whole() {
    // #667's first review pins `holds_path`: the file in any value form, never a longer name.
    for step in [
        "curl -o /etc/hosts/ https://example.com/h",
        "curl -o \"/etc/hosts\" https://example.com/h",
        "curl --output=/etc/hosts https://example.com/h",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref().is_some_and(|why| why.starts_with(UNSEEN)),
            "{step}: {why:?}"
        );
    }
    let why = refused("rclone copyto remote:b/hosts /etc/hosts.d/x");
    assert!(
        why.as_deref().is_some_and(|why| !why.starts_with(UNSEEN)),
        "{why:?}"
    );
}
