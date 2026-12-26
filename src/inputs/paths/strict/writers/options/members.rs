//! Extractions that keep a member's absolute path or its `..` components, and so write wherever
//! the archive says, whatever directory the command names: tar's `-P` (`--absolute-names`),
//! bsdtar's `-P` (`--absolute-paths`, `--insecure`), unzip's `-:` and 7-Zip's `-spf`. As root (a
//! GitHub `container:` job, a root image on CircleCI) a member `/etc/apt/apt.conf.d/x` sets what
//! the next `apt-get` runs, so an extraction "into /tmp" with one of these is refused, and so is
//! one by any other extractor whose manual doesn't say it strips both (`super::extractors`).

use super::super::super::carried::targets::{BSD_TAR_VALUES, GNU_TAR_VALUES, TAR_VALUES};

/// tar's and bsdtar's long options that keep absolute or `..` member names.
const TAR_LONG: &[&str] = &["--absolute-names", "--absolute-paths", "--insecure"];

/// Whether `program` with `args` extracts members where their own paths say.
pub(super) fn leave(program: &str, args: &[&str]) -> bool {
    match program {
        "tar" | "gtar" | "bsdtar" => args.iter().enumerate().any(|(index, text)| {
            // The letters that take a value differ: GNU tar's `-s` takes none, bsdtar's takes a
            // pattern. Plain `tar` may be either, so only letters that take one in both stop it.
            let values = match program {
                "gtar" => GNU_TAR_VALUES,
                "bsdtar" => BSD_TAR_VALUES,
                _ => TAR_VALUES,
            };
            if let Some(long) = text.strip_prefix("--") {
                // Programs accept a long option abbreviated (`--abs`).
                let name = long.split_once('=').map_or(long, |(name, _)| name);
                return name.len() >= 2
                    && TAR_LONG.iter().any(|option| option[2..].starts_with(name));
            }
            // A short cluster up to its first letter that takes a value (`-xPf a.tar`,
            // `-C/tmp/P` names a directory), or tar's old-style first word (`xPf`, `xsPf`).
            let letters = match text.strip_prefix('-') {
                Some(letters) => letters,
                None if index == 0 && !text.contains(['/', '.']) => text,
                None => return false,
            };
            letters
                .chars()
                .take_while(|letter| !values.contains(*letter))
                .any(|letter| letter == 'P')
        }),
        "unzip" => args.iter().any(|text| {
            text.strip_prefix('-')
                .is_some_and(|letters| !letters.starts_with('-') && letters.contains(':'))
        }),
        "7z" | "7za" | "7zr" | "7zz" => args.iter().any(|text| text.starts_with("-spf")),
        program => super::extractors::writes_anywhere(program, args),
    }
}

#[cfg(test)]
mod tests {
    use super::leave;

    #[test]
    fn absolute_or_climbing_members_are_found() {
        for (program, args) in [
            ("tar", &["-xPf", "a.tar", "-C", "/tmp/u"][..]),
            ("tar", &["--absolute-names", "-xf", "a.tar"]),
            ("tar", &["--abs", "-xf", "a.tar"]),
            ("tar", &["xPf", "a.tar"]),
            // GNU tar's `-s` (`--preserve-order`) takes no value.
            ("tar", &["-xsPf", "a.tar", "-C", "/tmp/u"]),
            ("tar", &["xsPf", "a.tar"]),
            ("gtar", &["-xsPf", "a.tar"]),
            // bsdtar's `-H` takes no value.
            ("bsdtar", &["-xHPf", "a.tar"]),
            ("bsdtar", &["-xPf", "a.tar"]),
            ("bsdtar", &["--insecure", "-xf", "a.tar"]),
            ("unzip", &["-:", "-o", "a.zip", "-d", "/tmp/u"]),
            ("unzip", &["-o:", "a.zip"]),
            ("7z", &["x", "-spf", "a.7z"]),
        ] {
            assert!(leave(program, args), "{program} {args:?}");
        }
    }

    #[test]
    fn ordinary_extractions_are_not() {
        for (program, args) in [
            ("tar", &["-xf", "a.tar", "-C", "/tmp/u"][..]),
            ("tar", &["-xzf", "a.tgz", "-C/tmp/P"]),
            ("tar", &["-xf", "P.tar"]),
            ("tar", &["xf", "a.tar"]),
            // bsdtar's `-s` takes a pattern: here `Pf`.
            ("bsdtar", &["-xsPf", "a.tar"]),
            ("unzip", &["-o", "a.zip", "-d", "/tmp/u"]),
            ("7z", &["x", "a.7z", "-o/tmp/u"]),
        ] {
            assert!(!leave(program, args), "{program} {args:?}");
        }
    }
}
