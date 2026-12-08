//! #350's system files: a write to `/etc/hosts`, apt's pins, or apt and docker files whose
//! content cigen reads in full and allows (`system.rs`), leaves the commands after it read. Each
//! way those files can make apt or dockerd run a file from the checkout keeps them refused.

use super::{moves, refused};

/// Why a command after a write a program may read is refused.
const WRITE: &str = "a command after a write to a file a program may read";

/// Why a write to apt's or dockerd's settings is refused, wherever it is in the step (#410).
const SETTINGS: &str = "a write to a program's settings";

/// `write`, then a command that reads the file it wrote.
fn then_apt(write: &str) -> String {
    format!("{write}\nsudo apt-get update && sudo apt-get install -y jq")
}

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

#[test]
fn content_cigen_reads_in_full_and_allows_is_harmless() {
    for write in [
        // mastodon's line, as upstream writes it
        "printf \"https://archive.ubuntu.com/ubuntu/\\tpriority:1\\nhttps://security.ubuntu.com/ubuntu/\\tpriority:2\\n\" | sudo tee /etc/apt/apt-mirrors.txt",
        "echo 'Acquire::Retries \"3\";' | sudo tee /etc/apt/apt.conf.d/80-retries",
        "printf 'APT::Install-Recommends \"false\";\\nAcquire::https::Timeout 30;\\n' | sudo tee -a /etc/apt/apt.conf.d/90-ci > /dev/null",
        "printf 'Acquire::Retries \"%s\";\\n' 5 > /etc/apt/apt.conf.d/80-retries",
        "echo 'deb https://packages.example.com/apt stable main contrib' | sudo tee /etc/apt/sources.list.d/example.list",
        "echo '{\"registry-mirrors\": [\"https://mirror.gcr.io\"], \"log-driver\": \"json-file\", \"mtu\": 1400}' | sudo tee /etc/docker/daemon.json",
        // No content rule
        "echo '127.0.0.1 db.local' | sudo tee -a /etc/hosts",
        "cat ci/hosts | sudo tee -a /etc/hosts",
        "printf 'Package: *\\nPin: release o=Ubuntu\\nPin-Priority: 900\\n' | sudo tee /etc/apt/preferences.d/pin",
    ] {
        read(&then_apt(write));
    }
}

#[test]
fn apt_conf_keys_that_name_a_program_are_refused() {
    for write in [
        "echo 'DPkg::Post-Invoke {\"sh tools/x.sh\";};' | sudo tee /etc/apt/apt.conf.d/99x",
        // A relative name has no `/`: it runs from the current directory.
        "echo 'DPkg::Post-Invoke {\"sh x.sh\";};' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'APT::Update::Pre-Invoke \"x\";' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'Dir::Bin::dpkg \"tools/dpkg\";' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'Acquire::Retries \"3\"; Dpkg::Options \"--force-confold\";' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo '#include \"x\";' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'Acquire { Retries \"3\"; };' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'Acquire::Retries \"3\"' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'Acquire::Retries \"x.sh\";' | sudo tee /etc/apt/apt.conf.d/99x",
        "echo 'Acquire::http::Proxy \"http://127.0.0.1:8000/\";' | sudo tee /etc/apt/apt.conf.d/99x",
    ] {
        refused_because(&then_apt(write), SETTINGS);
    }
}

#[test]
fn sources_and_mirrors_only_name_remote_repositories() {
    for write in [
        "echo 'deb [trusted=yes] https://x.example.com/ stable main' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb [signed-by=/usr/share/keyrings/x.gpg] https://x.example.com/ stable main' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb file:/home/runner/work/app/app/debs ./' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb https://x.example.com/ ./' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb http://127.0.0.1:8000/ stable main' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb http://localhost/ stable main' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb http://10.0.0.5/ stable main' | sudo tee /etc/apt/sources.list.d/x.list",
        "echo 'deb http://user@x.example.com/ stable main' | sudo tee /etc/apt/sources.list.d/x.list",
        // The deb822 format is another syntax, not read.
        "echo 'Types: deb' | sudo tee /etc/apt/sources.list.d/x.sources",
        "printf 'file:/home/runner/work/app/app/debs\\tpriority:1\\n' | sudo tee /etc/apt/apt-mirrors.txt",
        "printf 'http://127.0.0.1:8000/\\n' | sudo tee /etc/apt/apt-mirrors.txt",
        "printf 'https://x.example.com/\\tpriority:x\\n' | sudo tee /etc/apt/apt-mirrors.txt",
    ] {
        refused_because(&then_apt(write), SETTINGS);
    }
}

#[test]
fn daemon_json_keys_that_name_a_program_or_path_are_refused() {
    for write in [
        "echo '{\"runtimes\": {\"x\": {\"path\": \"./tool\"}}}' | sudo tee /etc/docker/daemon.json",
        "echo '{\"data-root\": \"/home/runner/work\"}' | sudo tee /etc/docker/daemon.json",
        "echo '{\"registry-mirrors\": [\"http://127.0.0.1:5000\"]}' | sudo tee /etc/docker/daemon.json",
        "echo '{\"log-driver\": \"./x\"}' | sudo tee /etc/docker/daemon.json",
        "echo '[]' | sudo tee /etc/docker/daemon.json",
    ] {
        refused_because(&then_apt(write), SETTINGS);
    }
}

#[test]
fn content_cigen_doesnt_see_in_full_is_refused() {
    for write in [
        "cat ci/apt.conf | sudo tee /etc/apt/apt.conf.d/99x",
        "printf \"$CONF\" | sudo tee /etc/apt/apt.conf.d/99x",
        "printf 'Acquire::Retries \"%d\";' 3 | sudo tee /etc/apt/apt.conf.d/99x",
        "printf 'Acquire::Retries \"%s\";' 3 4 | sudo tee /etc/apt/apt.conf.d/99x",
        "echo -e 'Acquire::Retries \"3\";' | sudo tee /etc/apt/apt.conf.d/99x",
        "printf 'Acquire::Retries \"3\";' | cat | sudo tee /etc/apt/apt.conf.d/99x",
        "printf 'Acquire::Retries \"3\";' > /dev/null; cat ci/x | sudo tee /etc/apt/apt.conf.d/99x",
        "{ cat ci/x; printf 'Acquire::Retries \"3\";'; } | sudo tee /etc/apt/apt.conf.d/99x",
        "sudo tee /etc/apt/apt.conf.d/99x < ci/x",
    ] {
        refused_because(&then_apt(write), SETTINGS);
    }
    // The copy #350 tried writes what cigen didn't see, refused at the copy (#410).
    refused_because(
        &then_apt("sudo cp /tmp/apt-mirrors.txt /etc/apt/apt-mirrors.txt"),
        SETTINGS,
    );
}

#[test]
fn other_system_and_home_files_stay_refused() {
    for target in [
        "/etc/profile.d/ci.sh",
        "/etc/environment",
        "/etc/ld.so.preload",
        "/etc/bash.bashrc",
        "/etc/sudoers.d/ci",
        "/etc/apt/apt.conf",
        "/etc/apt/apt.conf.d/../../profile",
        "/etc/apt/apt.conf.d/.hidden",
        "~/.bashrc",
    ] {
        refused_because(
            &then_apt(&format!("echo '127.0.0.1 x' | sudo tee {target}")),
            WRITE,
        );
    }
}
