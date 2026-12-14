//! #771: a checksum tool after a pipe hashes what the pipe hands it and runs none of it, as `wc`
//! counts it. Only the bare tool, and `shasum -a <bits>`, are read: with `-c`/`--check` it reads
//! file names from the pipe and opens those files, which may not be in the hash, and a flag cigen
//! doesn't name may do the same.

use super::refused;

#[test]
fn a_checksum_of_what_a_pipe_hands_it_is_read() {
    for step in [
        "HASH=\"$(cat db/schema.sql | shasum | awk '{print $1}')\"\necho \"$HASH\"",
        "cat db/schema.sql | sha256sum",
        "cat db/schema.sql | sha1sum",
        "cat db/schema.sql | sha512sum",
        "cat db/schema.sql | md5sum",
        "cat db/schema.sql | b2sum",
        "cat db/schema.sql | cksum",
        "cat db/schema.sql | shasum -a 256",
        "cat db/schema.sql | shasum -a 512256 | cut -d ' ' -f 1",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_check_or_any_other_flag_after_a_pipe_is_still_refused() {
    for step in [
        "cat vendor/SUMS | sha256sum -c",
        "cat vendor/SUMS | sha256sum --check",
        "cat vendor/SUMS | shasum --check",
        "cat vendor/SUMS | shasum -a 256 -c",
        "cat vendor/SUMS | md5sum -c",
        // A flag cigen doesn't name.
        "cat db/schema.sql | sha256sum --tag",
        "cat db/schema.sql | shasum -a",
        "cat db/schema.sql | shasum -a 999",
        "cat db/schema.sql | shasum -a \"$BITS\"",
        // A file argument: the tool hashes the file, and cigen doesn't place it.
        "cat db/schema.sql | sha256sum \"$F\"",
    ] {
        assert!(refused(step).is_some(), "{step} was read");
    }
}
