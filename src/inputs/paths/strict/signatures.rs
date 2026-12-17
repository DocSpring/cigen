//! A signature check that names only the signature reads a data file cigen doesn't hash (#637):
//! `gpg --verify vendor/tool.tgz.asc` finds and reads `vendor/tool.tgz`. A check is read only when
//! it names the signature and the data, two words or more, each one word for sure
//! (`gpg --verify x.asc x.tgz`): cigen hashes both. After `--verify` every word must be one of
//! them; `gpgv` may put the options this file knows before them. `--verify-files` finds each
//! signature's data the same way, and `gpg` with a file and no command may verify it by default,
//! so both are refused.

use super::lex::Word;

/// The programs that check a signature with `--verify`.
const GPG: &[&str] = &["gpg", "gpg2"];

/// The programs that only check signatures.
const GPGV: &[&str] = &["gpgv", "gpgv2"];

/// `gpgv` options that take the next word as their value.
const GPGV_VALUES: &[&str] = &[
    "--keyring",
    "--homedir",
    "--status-fd",
    "--logger-fd",
    "--output",
    "-o",
    "--weak-digest",
];

/// `gpgv` options that take no value.
const GPGV_FLAGS: &[&str] = &["--quiet", "-q", "--verbose", "-v", "--ignore-time-conflict"];

/// `gpg` commands other than a verify: with one, `gpg` doesn't take a default action on a file.
const GPG_COMMANDS: &[&str] = &[
    "--import",
    "--export",
    "--export-secret-keys",
    "--recv-keys",
    "--recv-key",
    "--receive-keys",
    "--refresh-keys",
    "--search-keys",
    "--fetch-keys",
    "--show-keys",
    "--dearmor",
    "--dearmour",
    "--enarmor",
    "--enarmour",
    "--decrypt",
    "--sign",
    "--clearsign",
    "--clear-sign",
    "--detach-sign",
    "--encrypt",
    "--symmetric",
    "--list-keys",
    "--list-public-keys",
    "--list-secret-keys",
    "--list-signatures",
    "--list-sigs",
    "--list-packets",
    "--fingerprint",
    "--print-md",
    "--print-mds",
    "--gen-key",
    "--generate-key",
    "--full-gen-key",
    "--full-generate-key",
    "--quick-gen-key",
    "--quick-generate-key",
    "--edit-key",
    "--delete-keys",
    "--delete-key",
    "--delete-secret-keys",
    "--import-ownertrust",
    "--export-ownertrust",
    "--card-status",
    "--version",
    "--help",
];

/// Letters of `gpg`'s short commands: sign, encrypt, decrypt, list keys, list secret keys,
/// detach-sign and symmetric.
const GPG_SHORT_COMMANDS: &str = "sedkKbc";

/// Whether `program` with `args` checks a signature and may read a data file it doesn't name.
pub(super) fn reads_unnamed(program: &str, args: &[Word]) -> bool {
    if GPGV.contains(&program) {
        return !names_data(args, GPGV_VALUES, GPGV_FLAGS);
    }
    if !GPG.contains(&program) {
        return false;
    }
    if args.iter().any(|word| word.text.starts_with("--verify-f")) {
        return true;
    }
    match args.iter().position(|word| verify(&word.text)) {
        Some(at) => !names_data(&args[at + 1..], &[], &[]),
        None => !commanded(args) && args.iter().any(|word| !option(word)),
    }
}

/// Whether `text` asks for a verify: `--verify` or a prefix GnuPG takes for it, read widely,
/// since a wider match only refuses more.
fn verify(text: &str) -> bool {
    text.len() > 2 && text.starts_with("--") && "--verify".starts_with(text)
}

/// Whether `word` is an option rather than an operand: `-` alone is standard input.
fn option(word: &Word) -> bool {
    word.text.len() > 1 && word.text.starts_with('-')
}

/// Whether `args` hold a command other than a verify.
fn commanded(args: &[Word]) -> bool {
    args.iter().any(|word| {
        let text = word.text.as_str();
        let name = text.split_once('=').map_or(text, |(name, _)| name);
        GPG_COMMANDS.contains(&name)
            || (text.starts_with('-')
                && !text.starts_with("--")
                && text.contains(|c| GPG_SHORT_COMMANDS.contains(c)))
    })
}

/// Whether `args` name the signature and its data: two operands or more, each one word for sure,
/// and every option one of `flags`, one of `values` with its value, or `--name=value`. After `--`
/// every word is an operand.
fn names_data(args: &[Word], values: &[&str], flags: &[&str]) -> bool {
    let mut words = args.iter();
    let mut operands = 0;
    let mut ended = false;
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        if word.split || word.glob || word.braced {
            return false;
        }
        if ended || !option(word) {
            operands += 1;
        } else if text == "--" {
            ended = true;
        } else if values.contains(&text) {
            words.next();
        } else if !(flags.contains(&text) || (text.starts_with("--") && text.contains('='))) {
            return false;
        }
    }
    operands >= 2
}
