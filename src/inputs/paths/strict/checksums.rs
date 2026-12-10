//! A checksum check reads the files its checklist names (#620): `sha256sum -c vendor/SHA256SUMS`
//! reads `vendor/tool.bin`, which cigen doesn't hash, so a change to it would leave the job
//! skipping. A check is read only after a pipe with no checklist file and no redirection that
//! reads (`proven::checks_sums` then asks the pipe for a checklist cigen sees whole); any other
//! (`-c FILE`, `-c < FILE`, `{ sha256sum -c; } < FILE`, on its own or through `sudo`) is refused.

use super::Refusal;
use super::lex::{Redirect, Word};
use super::unwrap;
use super::why::Why;

/// Programs that check checksums with `-c` or `--check`.
pub(super) const CHECKSUMS: &[&str] = &[
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "md5sum",
    "b2sum",
    "shasum",
    "cksum",
];

/// Whether `text` is `long` or a prefix of it GNU takes for it (`--ch` for `--check`): any
/// prefix past `--`, read widely, since a wider match only refuses more.
fn long(text: &str, long: &str) -> bool {
    text.len() > 2 && text.starts_with("--") && long.starts_with(text)
}

/// Refuses `name` with `args` and `redirects`, run itself or through a wrapper, when it checks a
/// checklist cigen can't follow: any check but one after a pipe that reads only the pipe.
pub(super) fn check(
    name: &str,
    args: &[Word],
    redirects: &[Redirect],
    piped: bool,
    at: usize,
) -> Result<(), Refusal> {
    let (program, args) = unwrap::unwrapped(name, args).unwrap_or((name, args));
    let unfollowed = CHECKSUMS.contains(&program)
        && checks(args)
        && !(piped && super::proven::checks_sums(program, args, redirects));
    match unfollowed {
        true => Err((Why::ChecksumFiles, at)),
        false => Ok(()),
    }
}

/// Whether `args` ask for a check: `--check`, or `-c` alone or in a cluster.
pub(super) fn checks(args: &[Word]) -> bool {
    args.iter().any(|word| {
        let text = word.text.as_str();
        long(text, "--check")
            || (text.starts_with('-') && !text.starts_with("--") && text.contains('c'))
    })
}

/// Whether `args` name no checklist file: every operand is `-`. After `--` every word but `-` is
/// one, and `-a` takes the algorithm.
pub(super) fn stdin_only(args: &[Word]) -> bool {
    let mut words = args.iter().map(|word| word.text.as_str());
    let mut ended = false;
    while let Some(text) = words.next() {
        if !ended && text == "--" {
            ended = true;
        } else if !ended && (text == "-a" || long(text, "--algorithm")) {
            words.next();
        } else if text != "-" && (ended || !text.starts_with('-')) {
            return false;
        }
    }
    true
}
