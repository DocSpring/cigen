//! Options of programs that otherwise run none of their arguments, read positively: tar's
//! (`--to-command`, `--checkpoint-action=exec=`, `-I` run a program), rsync's remote shell
//! (`-e`), and ssh's and scp's (`-o ProxyCommand=`, `-F`, `-S`). Programs accept a long option
//! abbreviated (`--to-c`), so a long option must be one of the list in full.

mod extractors;
mod members;

use super::Refusal;
use super::Word;
use crate::inputs::paths::strict::why::Why;

/// tar's short options that take no value, and those that take one.
const TAR_SHORT: (&str, &str) = ("AcdrtuxvzjJaZpkOmhWSPlBiswUGM", "fCTXHbgNKVL");

/// tar's long options, each with `=` and its value or alone.
const TAR_LONG: &[&str] = &[
    "--create",
    "--extract",
    "--get",
    "--list",
    "--append",
    "--update",
    "--diff",
    "--compare",
    "--delete",
    "--file",
    "--directory",
    "--gzip",
    "--gunzip",
    "--ungzip",
    "--bzip2",
    "--xz",
    "--lzma",
    "--lzip",
    "--lzop",
    "--zstd",
    "--auto-compress",
    "--verbose",
    "--verify",
    "--wildcards",
    "--no-wildcards",
    "--same-owner",
    "--no-same-owner",
    "--same-permissions",
    "--preserve-permissions",
    "--no-same-permissions",
    "--numeric-owner",
    "--owner",
    "--group",
    "--mode",
    "--mtime",
    "--sort",
    "--format",
    "--exclude",
    "--exclude-from",
    "--exclude-vcs",
    "--exclude-vcs-ignores",
    "--exclude-caches",
    "--strip-components",
    "--transform",
    "--xform",
    "--overwrite",
    "--keep-old-files",
    "--skip-old-files",
    "--keep-newer-files",
    "--touch",
    "--warning",
    "--totals",
    "--files-from",
    "--null",
    "--anchored",
    "--no-anchored",
    "--recursion",
    "--no-recursion",
    "--dereference",
    "--hard-dereference",
    "--one-file-system",
    "--absolute-names",
    "--atime-preserve",
    "--blocking-factor",
    "--record-size",
    "--ignore-failed-read",
    "--ignore-zeros",
    "--checkpoint",
    "--sparse",
    "--posix",
    "--pax-option",
    "--xattrs",
    "--no-xattrs",
    "--acls",
    "--no-acls",
    "--selinux",
    "--remove-files",
    "--unlink-first",
    "--recursive-unlink",
    "--listed-incremental",
    "--incremental",
    "--to-stdout",
    "--show-transformed-names",
    "--delay-directory-restore",
    "--occurrence",
    "--label",
    "--level",
    "--force-local",
    "--no-overwrite-dir",
    "--ignore-case",
    "--no-ignore-case",
    "--preserve-order",
    "--same-order",
    "--check-links",
    "--clamp-mtime",
    "--full-time",
    "--utc",
    "--quiet",
    "--help",
    "--version",
];

/// ssh's settings (`-o KEY=VALUE`) that run nothing and name no file it runs. Any other
/// (`ProxyCommand`, `LocalCommand`, `PermitLocalCommand`, `Match`) is refused.
const SSH_KEYS: &[&str] = &[
    "batchmode",
    "stricthostkeychecking",
    "userknownhostsfile",
    "connecttimeout",
    "port",
    "user",
    "identitiesonly",
    "identityfile",
    "loglevel",
    "serveraliveinterval",
    "serveralivecountmax",
];
/// Refuses the options of `program` with `args` that may run a program.
pub(super) fn check(program: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    if members::leave(program, &texts) {
        return Err((Why::SystemSettings, at));
    }
    let fine = match program {
        "tar" | "gtar" | "bsdtar" => tar(program, &texts),
        "rsync" => rsync(&texts),
        "ssh" | "scp" | "sftp" => ssh(&texts, program),
        _ => true,
    };
    if fine {
        Ok(())
    } else {
        Err((Why::OptionRuns, at))
    }
}

/// Whether tar's options run nothing: each long one is on [`TAR_LONG`], each letter of a cluster
/// (or of the first word, in tar's old style: `tar czf a.tgz src`) on [`TAR_SHORT`]. bsdtar's
/// `-s` takes a pattern (`-s/old/new/`), GNU tar's none.
fn tar(program: &str, texts: &[&str]) -> bool {
    let takes_value =
        |letter: char| TAR_SHORT.1.contains(letter) || program == "bsdtar" && letter == 's';
    let mut rest = texts.iter().enumerate();
    while let Some((index, text)) = rest.next() {
        if *text == "--" {
            return true;
        }
        if text.starts_with("--") {
            let name = text.split_once('=').map_or(*text, |(name, _)| name);
            if !TAR_LONG.contains(&name) {
                return false;
            }
            // `--checkpoint-action` isn't on the list; `--checkpoint=N` is.
            continue;
        }
        let letters = match text.strip_prefix('-') {
            Some(letters) if !letters.is_empty() => letters,
            _ if index == 0 && !text.contains(['/', '.']) => text,
            _ => continue,
        };
        for (at, letter) in letters.char_indices() {
            if takes_value(letter) {
                // A value joined to it (`-Cdir`) ends the cluster; in the old style each takes
                // the next word.
                if at + 1 == letters.len() || index == 0 && !text.starts_with('-') {
                    rest.next();
                }
                if text.starts_with('-') {
                    break;
                }
            } else if !TAR_SHORT.0.contains(letter) {
                return false;
            }
        }
    }
    true
}

/// Whether rsync runs nothing named in its options: a remote shell (`-e`, `--rsh`) only as
/// `ssh` with options [`ssh`] lets stand, and no `--rsync-path`.
fn rsync(texts: &[&str]) -> bool {
    let mut rest = texts.iter();
    while let Some(text) = rest.next() {
        let shell = if let Some(value) = text.strip_prefix("--rsh=") {
            Some(value)
        } else if text.starts_with("--") {
            let name = text.split_once('=').map_or(*text, |(name, _)| name);
            if name.len() > 2 && ("--rsh".starts_with(name) || "--rsync-path".starts_with(name)) {
                if name == "--rsh" {
                    rest.next().copied()
                } else {
                    return false;
                }
            } else {
                continue;
            }
        } else if let Some(letters) = text.strip_prefix('-').filter(|l| !l.is_empty()) {
            match letters.find('e') {
                Some(at) if at + 1 == letters.len() => rest.next().copied(),
                Some(at) => Some(&letters[at + 1..]),
                None => continue,
            }
        } else {
            continue;
        };
        let Some(shell) = shell else {
            return false;
        };
        // rsync splits the remote shell honouring quotes and backslashes, so a value holding one
        // isn't split here as rsync would.
        if shell.contains(['\'', '"', '\\']) {
            return false;
        }
        let words: Vec<&str> = shell.split_whitespace().collect();
        if words.first() != Some(&"ssh") || !ssh(&words[1..], "ssh") {
            return false;
        }
    }
    true
}

/// Whether ssh's, scp's or sftp's options run nothing: no `-F` config file, no `-I` library, no
/// `-o` but one of [`SSH_KEYS`], and for scp and sftp no program of their own (`-S`, `-D`) or
/// sftp batch file (`-b`, whose `!` lines run). ssh reads options after the host too, up to the
/// remote command; scp and sftp read every word.
fn ssh(texts: &[&str], program: &str) -> bool {
    let (refused, values) = match program {
        "ssh" => ("FI", "BbcDEeFIiJLlmOoPpQRSWw"),
        "scp" => ("FISD", "cDFiJloPSX"),
        _ => ("FISDb", "BbcDFiJloPRSsX"),
    };
    let mut host = false;
    let mut rest = texts.iter();
    while let Some(text) = rest.next() {
        let Some(letters) = text.strip_prefix('-').filter(|l| !l.is_empty()) else {
            if program == "ssh" && std::mem::replace(&mut host, true) {
                // The remote command, which runs on the host.
                return true;
            }
            continue;
        };
        if letters.starts_with('-') {
            return false;
        }
        for (at, letter) in letters.char_indices() {
            if refused.contains(letter) {
                return false;
            }
            if !values.contains(letter) {
                continue;
            }
            let joined = &letters[at + 1..];
            let value = if joined.is_empty() {
                rest.next().copied().unwrap_or("")
            } else {
                joined
            };
            if letter == 'o' {
                let key = value.split(['=', ' ']).next().unwrap_or("");
                if !SSH_KEYS.contains(&key.to_ascii_lowercase().as_str()) {
                    return false;
                }
            }
            break;
        }
    }
    true
}
