//! STATUS known problem 59: extractors other than tar, bsdtar, unzip and 7-Zip weren't checked
//! for member paths. Each may write an absolute or `..` member wherever the archive says: as root
//! (a container job), a committed archive holding `/etc/apt/apt.conf.d/99x` sets what the next
//! `apt-get` runs, and an edit to the script it names didn't move the hash. One is now refused
//! when it extracts, unless its manual says it strips both
//! (`strict/writers/options/extractors.rs`).

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture_in};

/// What generate says of a write that may land anywhere outside the project.
const OUTSIDE: &str = "a write outside the project";

#[test]
fn an_extraction_that_may_write_anywhere_always_runs() {
    for step in [
        "cpio -idm < tools/a.cpio",
        "cpio -i --no-absolute-filenames < tools/a.cpio",
        "cpio --extract -d < tools/a.cpio",
        "sudo cpio -idm < tools/a.cpio",
        "/usr/bin/cpio -idm < tools/a.cpio",
        "bsdcpio -i < tools/a.cpio",
        "jar xf tools/a.jar",
        "jar -xPf tools/a.jar",
        "python3 -m tarfile -e tools/a.tar /tmp/u",
        "python3.12 -m tarfile -e tools/a.tar /tmp/u",
        "py -m tarfile -e tools/a.tar /tmp/u",
        "python3 -I -m tarfile -e tools/a.tar /tmp/u",
        "python3 -Im tarfile -e tools/a.tar /tmp/u",
        "python3 -Bm tarfile -e tools/a.tar /tmp/u",
        "python3 -Imtarfile -e tools/a.tar /tmp/u",
        "pax -r -f tools/a.pax",
        "dpkg -x tools/a.deb /tmp/u",
        "dpkg-deb -x tools/a.deb /tmp/u",
        "ar xP tools/a.a",
        "unrar x tools/a.rar /tmp/u/",
        "unar -o /tmp/u tools/a.rar",
        "ditto -xk tools/a.zip /tmp/u",
        "unsquashfs -d /tmp/u tools/a.sqfs",
        "cabextract -d /tmp/u tools/a.cab",
        "bsdunzip -o tools/a.zip -d /tmp/u",
        "lha -xw=/tmp/u tools/a.lzh",
        "lhasa x tools/a.lzh",
        "arj x tools/a.arj",
    ] {
        let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
        let warning = always_runs_warning(&repo).unwrap_or_default();
        assert!(warning.contains(OUTSIDE), "{step}: {warning}");
    }
}

/// The same programs' other commands, and extractions whose manuals say they strip both, read
/// as before.
#[test]
fn listing_creating_and_safe_extractions_still_skip() {
    for step in [
        "find src | cpio -o -H newc > /tmp/a.cpio",
        "python3 -m zipfile -e tools/a.zip /tmp/u",
        "python3 -m tarfile -l tools/a.tar",
        // Another module's `-e`.
        "python3 -m pip install -e .",
        "jar tf tools/a.jar",
        "ar x tools/a.a",
        "unrar l tools/a.rar",
        "lsar tools/a.rar",
        "bsdunzip -l tools/a.zip",
        "lha l tools/a.lzh",
        "arj l tools/a.arj",
    ] {
        let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
        let warning = always_runs_warning(&repo);
        assert!(
            !warning.as_deref().unwrap_or_default().contains(OUTSIDE),
            "{step}: {warning:?}"
        );
    }
}
