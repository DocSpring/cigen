//! Extractors other than tar, bsdtar, unzip and 7-Zip (STATUS 59), each of which may write a
//! member's absolute or `..` path wherever the archive says. One is refused when it extracts,
//! unless its own manual says it strips both. Checked, with what each does by default:
//!
//! - GNU `cpio -i` (2.15, tried): writes both. `--no-absolute-filenames` strips a leading `/` and
//!   `../`, but older releases strip only `/` and the manual promises nothing for `..`, so every
//!   copy-in (`-i`, `--extract`) is refused, `bsdcpio`'s too. Copy-out (`-o`) and pass-through
//!   (`-p`, names from standard input) extract no archive.
//! - `jar x`: its manual says nothing of member paths, and a hidden `-P` keeps both.
//! - `python -m tarfile -e`: Python before 3.14 extracts with no filter (3.13, tried: writes both).
//!   `-m zipfile -e` strips both, as its documentation says.
//! - `pax -r`: its manual's `-s` example shows absolute members written where they say.
//! - `dpkg -x` and `dpkg-deb -x`, `-X`, `-R`: GNU tar does the extracting (tried: it refuses `..`
//!   and strips `/`), but dpkg-deb's manual promises nothing, and it may run another tar.
//! - `ar` with `P` among its modifiers: "use full path names". GNU ar 2.44 refuses an absolute
//!   member even then (tried), older releases needn't. `ar x` alone writes base names.
//! - `unrar x` and `e`, `unar`, `ditto -x`, `unsquashfs`, `cabextract`, `bsdunzip`, `lha` and
//!   `lhasa` (`x`, `e`), `arj` (`x`, `e`): their manuals say nothing of absolute or `..` names.
//!   `lsar` only lists.

/// The extractions of `program` (a base name) with `args` that may write where their members'
/// own paths say.
pub(super) fn writes_anywhere(program: &str, args: &[&str]) -> bool {
    let first = args.first().copied().unwrap_or_default();
    match program {
        "cpio" | "bsdcpio" => args.iter().any(|text| {
            *text == "--extract"
                || text
                    .strip_prefix('-')
                    .is_some_and(|letters| !letters.starts_with('-') && letters.contains('i'))
        }),
        // `jar xf a.jar`, `jar -xf a.jar`, `jar --extract`.
        "jar" => args.iter().enumerate().any(|(index, text)| {
            *text == "--extract"
                || text
                    .strip_prefix('-')
                    .is_some_and(|letters| !letters.starts_with('-') && letters.contains('x'))
                || (index == 0 && !text.starts_with('-') && text.contains('x'))
        }),
        "pax" => args.iter().any(|text| {
            text.strip_prefix('-')
                .is_some_and(|letters| !letters.starts_with('-') && letters.contains('r'))
        }),
        "dpkg" => args
            .iter()
            .any(|text| matches!(*text, "-x" | "-X" | "--extract" | "--vextract")),
        "dpkg-deb" => args.iter().any(|text| {
            matches!(
                *text,
                "-x" | "-X" | "-R" | "--extract" | "--vextract" | "--raw-extract"
            )
        }),
        // The operation and its modifiers are the first word, with or without a `-`.
        "ar" => {
            let letters = first.strip_prefix('-').unwrap_or(first);
            letters.contains('x') && letters.contains('P')
        }
        "unrar" => matches!(first, "x" | "e"),
        // `lha x a.lzh`, `lha -xw=/tmp a.lzh`: the command is the first word's first letter.
        "lha" | "lhasa" => {
            let letters = first.strip_prefix('-').unwrap_or(first);
            letters.starts_with(['x', 'e'])
        }
        "arj" => matches!(first, "x" | "e"),
        // bsdunzip extracts unless it lists, tests or writes to standard output.
        "bsdunzip" => !args.iter().any(|text| {
            text.strip_prefix('-').is_some_and(|letters| {
                !letters.starts_with('-') && letters.contains(['l', 't', 'v', 'Z', 'p'])
            })
        }),
        "unar" | "unsquashfs" | "cabextract" => true,
        "ditto" => args.iter().any(|text| {
            text.strip_prefix('-')
                .is_some_and(|letters| !letters.starts_with('-') && letters.contains('x'))
        }),
        program if python(program) => tarfile_extract(args),
        _ => false,
    }
}

/// Whether `program` is a Python interpreter (`python`, `python3`, `python3.12`, `py`, `pypy3`).
fn python(program: &str) -> bool {
    let version = |rest: &str| rest.chars().all(|c| c.is_ascii_digit() || c == '.');
    program == "py"
        || ["python", "pypy"]
            .iter()
            .any(|name| program.strip_prefix(name).is_some_and(version))
}

/// Python's options that take no value, which may come before `m` in one cluster (`-Im`).
const PYTHON_FLAGS: &str = "bBdEhiIOPqRsSuvVx";

/// Whether a Python command with `args` runs `tarfile`'s extraction: `-m tarfile`, after any
/// interpreter options, then `-e` or `--extract`. `m` may end a cluster of options that take no
/// value (`-Im tarfile`), or the module may follow it in the same word (`-mtarfile`, `-Imtarfile`).
fn tarfile_extract(args: &[&str]) -> bool {
    let module = args.iter().enumerate().find_map(|(index, text)| {
        let letters = text
            .strip_prefix('-')
            .filter(|rest| !rest.starts_with('-'))?;
        let (flags, module) = letters.split_once('m')?;
        if !flags.chars().all(|flag| PYTHON_FLAGS.contains(flag)) {
            return None;
        }
        match module {
            "" => args.get(index + 1).map(|module| (*module, index + 2)),
            module => Some((module, index + 1)),
        }
    });
    let Some((module, after)) = module else {
        return false;
    };
    module == "tarfile"
        && args[after.min(args.len())..]
            .iter()
            .any(|text| matches!(*text, "-e" | "--extract"))
}

#[cfg(test)]
mod tests {
    use super::writes_anywhere;

    #[test]
    fn extractions_that_may_write_anywhere_are_found() {
        for (program, args) in [
            ("cpio", &["-idm"][..]),
            ("cpio", &["-i", "--no-absolute-filenames"]),
            ("cpio", &["--extract", "-d"]),
            ("bsdcpio", &["-i"]),
            ("jar", &["xf", "a.jar"]),
            ("jar", &["-xPf", "a.jar"]),
            ("jar", &["--extract", "--file", "a.jar"]),
            ("python3", &["-m", "tarfile", "-e", "a.tar", "/tmp/u"]),
            ("python3.12", &["-m", "tarfile", "--extract", "a.tar"]),
            ("py", &["-m", "tarfile", "-e", "a.tar"]),
            ("python3", &["-I", "-m", "tarfile", "-e", "a.tar"]),
            ("python", &["-mtarfile", "-e", "a.tar"]),
            ("python3", &["-Im", "tarfile", "-e", "a.tar"]),
            ("python3", &["-Bm", "tarfile", "-e", "a.tar"]),
            ("python3", &["-Imtarfile", "-e", "a.tar"]),
            ("bsdunzip", &["-o", "a.zip", "-d", "/tmp/u"]),
            ("lha", &["x", "a.lzh"]),
            ("lha", &["-xqw=/tmp/u", "a.lzh"]),
            ("lhasa", &["e", "a.lzh"]),
            ("arj", &["x", "a.arj"]),
            ("pax", &["-r", "-f", "a.pax"]),
            ("pax", &["-rw", "src", "/tmp/u"]),
            ("dpkg", &["-x", "a.deb", "/tmp/u"]),
            ("dpkg-deb", &["--extract", "a.deb", "/tmp/u"]),
            ("dpkg-deb", &["-R", "a.deb", "/tmp/u"]),
            ("ar", &["xP", "a.a"]),
            ("ar", &["-xP", "a.a"]),
            ("unrar", &["x", "a.rar"]),
            ("unrar", &["e", "a.rar"]),
            ("unar", &["-o", "/tmp/u", "a.rar"]),
            ("unsquashfs", &["a.sqfs"]),
            ("cabextract", &["-d", "/tmp/u", "a.cab"]),
            ("ditto", &["-xk", "a.zip", "/tmp/u"]),
            ("ditto", &["-x", "a.cpio", "/tmp/u"]),
        ] {
            assert!(writes_anywhere(program, args), "{program} {args:?}");
        }
    }

    #[test]
    fn other_commands_of_the_same_programs_are_not() {
        for (program, args) in [
            ("cpio", &["-o", "-H", "newc"][..]),
            ("cpio", &["-pdm", "/tmp/u"]),
            ("jar", &["cf", "a.jar", "src"]),
            ("jar", &["tf", "a.jar"]),
            ("python3", &["-m", "zipfile", "-e", "a.zip", "/tmp/u"]),
            ("python3", &["-m", "tarfile", "-l", "a.tar"]),
            ("python3", &["tools/x.py", "-m", "tarfile"]),
            ("python3", &["-m", "pip", "install", "-e", "."]),
            ("pax", &["-w", "-f", "a.pax", "src"]),
            ("dpkg", &["-i", "a.deb"]),
            ("dpkg-deb", &["--info", "a.deb"]),
            ("ar", &["x", "a.a"]),
            ("ar", &["rcP", "a.a", "x.o"]),
            ("unrar", &["l", "a.rar"]),
            ("ditto", &["-c", "-k", "src", "a.zip"]),
            ("lsar", &["a.rar"]),
            // `-c` takes the program: an `m` after it is part of the program.
            ("python3", &["-cm", "tarfile", "-e"]),
            ("bsdunzip", &["-l", "a.zip"]),
            ("lha", &["l", "a.lzh"]),
            ("arj", &["l", "a.arj"]),
        ] {
            assert!(!writes_anywhere(program, args), "{program} {args:?}");
        }
    }
}
