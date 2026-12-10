//! #620: a checksum check reads the files its checklist names, which cigen doesn't hash.

use super::refused;

#[test]
fn a_checklist_from_a_file_refuses() {
    for step in [
        "sha256sum -c vendor/SHA256SUMS",
        "sha256sum --check vendor/SHA256SUMS",
        "sha256sum -c < vendor/SHA256SUMS",
        "sha256sum -c - < vendor/SHA256SUMS",
        "sha256sum -c 0< vendor/SHA256SUMS",
        "{ sha256sum -c; } < vendor/SHA256SUMS",
        "shasum -a 256 -c vendor/SHA256SUMS",
        "md5sum -c vendor/MD5SUMS",
        "sudo sha256sum -c vendor/SHA256SUMS",
        "sha256sum -c -- -SUMS",
        "sha256sum -c",
        "if sha256sum -c vendor/SHA256SUMS; then echo ok; fi",
        // #633's review: `!` hands the check no pipe; GNU long-option prefixes; coreutils 9's cksum.
        "if ! sha256sum -c; then exit 1; fi < vendor/SHA256SUMS",
        "{ ! sha256sum -c; } < vendor/SHA256SUMS",
        "! sha256sum -c vendor/SHA256SUMS",
        "sha256sum --ch vendor/SHA256SUMS",
        "sha256sum --c vendor/SHA256SUMS",
        "sha256sum --check vendor/SHA256SUMS",
        "cksum -c vendor/SHA256SUMS",
        "cksum -a sha256 --check vendor/SHA256SUMS",
        "cksum --algorithm=sha256 -c < vendor/SHA256SUMS",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.starts_with("a checksum check")),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn computing_a_sum_still_reads() {
    for step in [
        "sha256sum vendor/tool.bin",
        "sha256sum vendor/tool.bin > /tmp/sum.txt",
        "md5sum -b x",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_piped_checklist_in_other_spellings_still_reads() {
    for step in [
        "echo \"abc  /tmp/t\" | sha256sum --ch",
        "echo \"abc  /tmp/t\" | cksum -a sha256 -c",
        "echo \"abc  /tmp/t\" | cksum --al sha256 --check",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
    for step in ["cksum vendor/tool.bin", "cksum -a sha256 vendor/tool.bin"] {
        assert_eq!(refused(step), None, "{step}");
    }
}
