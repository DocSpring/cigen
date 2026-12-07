//! The release folder the install tests serve cigen from rebuilds itself when something emptied
//! it. CI's `Swatinem/rust-cache` restores `target/` with files taken out of it, and a folder
//! left without its archive failed every test that installs cigen (run 47592249886).

use crate::support;

use support::release::{VERSION, complete, release_dir, target};

#[test]
fn a_release_folder_missing_its_archive_or_checksum_is_rebuilt() {
    // Its own name, so the folders other test binaries share aren't touched.
    let name = "rebuild-check";
    let dir = release_dir(name, false);
    assert!(complete(&dir), "{}", dir.display());
    let asset = format!("cigen-{}.tar.gz", target());
    let release = dir.join(format!("v{VERSION}"));
    let archive = release.join(&asset);
    let checksum = release.join(format!("{asset}.sha256"));

    std::fs::remove_file(&archive).unwrap();
    assert!(!complete(&dir));
    assert_eq!(release_dir(name, false), dir);
    assert!(complete(&dir), "the archive wasn't rebuilt");

    std::fs::remove_file(&checksum).unwrap();
    assert_eq!(release_dir(name, false), dir);
    assert!(complete(&dir), "the checksum wasn't rebuilt");

    std::fs::write(&archive, "").unwrap();
    assert!(!complete(&dir));
    assert_eq!(release_dir(name, false), dir);
    assert!(complete(&dir), "the empty archive wasn't rebuilt");

    // The whole `v<version>` folder gone, as a cache restore can leave it.
    std::fs::remove_dir_all(&release).unwrap();
    assert_eq!(release_dir(name, false), dir);
    assert!(complete(&dir), "the release wasn't rebuilt");
    // Nothing moved aside is left behind.
    let leftovers: Vec<_> = std::fs::read_dir(dir.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|file| {
            file.contains("incomplete-rebuild-check") || file.contains("staging-rebuild-check")
        })
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}
