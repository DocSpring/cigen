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
