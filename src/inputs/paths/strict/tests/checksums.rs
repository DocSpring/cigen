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

#[test]
fn other_checkers_of_a_checklist_refuse() {
    // #637: each reads the files its checklist names, as the coreutils tools do.
    for step in [
        "rhash -c vendor/checksums.sha3",
        "rhash --check vendor/checksums.sha3",
        "rhash --check-embedded vendor/tool_ABCD1234.tgz",
        "rhash --ch vendor/checksums.sha3",
        "rhash -rc vendor",
        "echo \"abc  /tmp/t\" | rhash -c -",
        "sha3sum -c vendor/SHA3SUMS",
        "sha3sum -a 256 --check vendor/SHA3SUMS",
        "b3sum -c vendor/B3SUMS",
        "xxhsum -c vendor/XXHSUMS",
        "sudo rhash -c vendor/checksums.sha3",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.starts_with("a checksum check")),
            "{step}: {why:?}"
        );
    }
    for step in [
        "rhash --sha3-256 vendor/tool.tgz",
        "rhash -C vendor/tool.tgz",
        "sha3sum vendor/tool.tgz",
        "echo \"abc  /tmp/t\" | sha3sum -c",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_signature_check_that_finds_its_data_file_refuses() {
    // #637: with the signature alone, gpg reads the data file the signature's name points to.
    for step in [
        "gpg --verify vendor/tool.tgz.asc",
        "gpg --batch --verify vendor/tool.tgz.asc",
        "gpg --veri vendor/tool.tgz.asc",
        "gpg --verify --keyring vendor/key.gpg vendor/tool.tgz.asc vendor/tool.tgz",
        "gpg --verify vendor/*.asc",
        "gpg --verify $SIG",
        "gpg --verify vendor/tool.{tgz.asc,tgz}",
        "gpg2 --verify vendor/tool.tgz.asc",
        "sudo gpg --verify vendor/tool.tgz.asc",
        "gpgv vendor/tool.tgz.asc",
        "gpgv --keyring vendor/key.gpg vendor/tool.tgz.asc",
        "gpgv --unknown vendor/tool.tgz.asc vendor/tool.tgz",
        "gpg vendor/tool.tgz.asc",
        "gpg --batch vendor/tool.tgz.asc",
        "gpg --verify-files vendor/tool.tgz.asc",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.starts_with("a signature check")),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn a_signature_check_that_names_its_data_still_reads() {
    for step in [
        "gpg --verify vendor/tool.tgz.asc vendor/tool.tgz",
        "gpg --batch --verify \"vendor/tool.tgz.asc\" vendor/tool.tgz",
        "gpg --verify -- vendor/tool.tgz.asc vendor/tool.tgz",
        "gpgv --keyring vendor/key.gpg vendor/tool.tgz.asc vendor/tool.tgz",
        "gpgv --keyring=vendor/key.gpg -q vendor/tool.tgz.asc vendor/tool.tgz",
        "gpg --batch --import vendor/key.asc",
        "gpg --dearmor -o vendor/key.gpg vendor/key.asc",
        "gpg -d vendor/secret.gpg",
        "gpg --list-keys",
        "gpg --version",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}
