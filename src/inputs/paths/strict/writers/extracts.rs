//! Writes that may make links cigen can't see (#588): an archive extracted (`tar x`, `unzip`,
//! `ditto -x`, `7z x`), which may hold any, a git command that brings in another tree's files,
//! a patch, and any write cigen doesn't know to make none. Each records where it lands, or
//! anywhere ([`Made::Extract`]); the step walk reads any path under it as through a link.

use super::copies::{Made, unquoted};

/// Programs whose writes make no link: downloads and edits of the files they name, single-file
/// compressors, awk's redirections (one that runs a command is refused: `Inline::Runs`), and
/// the rest of the writers that write a regular file.
const NO_LINKS: &[&str] = &[
    "curl", "wget", "shuf", "iconv", "find", "openssl", "truncate", "split", "install", "sed",
    "gsed", "gunzip", "bunzip2", "unxz", "unzstd", "gzip", "xz", "bzip2", "zstd", "lz4", "lzma",
    "brotli", "compress", "awk", "gawk", "mawk", "nawk",
];

/// git subcommands that change the work tree (`git_writes`): any other `git_writes` accepts
/// writes only an output file (`git diff --output`, `git archive -o`).
const GIT_TREE: &[&str] = &[
    "checkout",
    "switch",
    "restore",
    "reset",
    "clone",
    "pull",
    "merge",
    "rebase",
    "cherry-pick",
    "revert",
    "apply",
    "am",
    "stash",
    "worktree",
    "submodule",
    "sparse-checkout",
    "mv",
    "init",
];

/// git's subcommand and the words after it, past git's own options: `-c` and `--config-env`
/// take the next word (`git_writes` refuses any other option that takes one).
pub(super) fn git_subcommand(args: &[String]) -> Option<(&str, &[String])> {
    let mut at = 0;
    while let Some(word) = args.get(at) {
        match word.as_str() {
            "-c" | "--config-env" => at += 2,
            word if word.starts_with('-') => at += 1,
            word => return Some((word, &args[at + 1..])),
        }
    }
    None
}

/// The links a write by `name` with `args` may make that a copy ([`super::copies::copy`]) or a
/// named link doesn't record: where an archive lands, a clone's folder, or anywhere for a write
/// cigen can't place. Empty for a program on [`NO_LINKS`], one that writes only HEAD's own
/// files, and a copy or link, recorded already.
pub(super) fn extracted(name: &str, args: &[String]) -> Vec<Made> {
    let args: Vec<String> = (args.iter())
        .map(|word| unquoted(word).unwrap_or_else(|| word.clone()))
        .collect();
    let copies = matches!(name, "cp" | "mv" | "rsync" | "ln" | "link" | "ditto")
        && !(name == "ditto" && args.iter().any(|word| word == "-x"));
    if NO_LINKS.contains(&name) || copies {
        return Vec::new();
    }
    if name == "git" {
        return git(&args);
    }
    if name == "gh" && args.iter().any(|word| word == "download") {
        // `gh release download` and `gh run download` write the files a release or run holds.
        return Vec::new();
    }
    match extracted_by(name, &args) {
        Some(made) => made,
        None => vec![Made::Extract(None)],
    }
}

/// The links a git command that changes the work tree may make: none for one that writes only
/// HEAD's own files, whose links the checkout's index lists; a clone's or worktree's folder;
/// anywhere for another tree (`checkout REF`, `pull`, `apply`, `stash`).
fn git(args: &[String]) -> Vec<Made> {
    let Some((subcommand, rest)) = git_subcommand(args) else {
        return Vec::new();
    };
    // A word that names a commit or a patch, not a path after `--`.
    let named = || {
        (rest.iter())
            .take_while(|word| *word != "--")
            .any(|word| !word.starts_with('-'))
    };
    let operands =
        || -> Vec<&String> { rest.iter().filter(|word| !word.starts_with('-')).collect() };
    let anywhere = vec![Made::Extract(None)];
    match subcommand {
        subcommand if !GIT_TREE.contains(&subcommand) => Vec::new(),
        // A copy, recorded already ([`super::copies::copy`]).
        "mv" => Vec::new(),
        // HEAD's own files: the index lists their links. A submodule is checked out at HEAD's
        // pin (a move past it is refused: `refuse_submodule_moves`).
        "init" | "sparse-checkout" | "submodule" => Vec::new(),
        "restore"
            if !rest
                .iter()
                .any(|word| word == "-s" || word.starts_with("--source")) =>
        {
            Vec::new()
        }
        "checkout" | "reset" if !named() => Vec::new(),
        "clone" => {
            // The folder is the second operand; options that take a value are written with `=`
            // or leave more operands than two, which reads as anywhere.
            let valued = [
                "-b", "--branch", "--depth", "-o", "--origin", "-c", "--config",
            ];
            let mut operands = Vec::new();
            let mut words = rest.iter();
            while let Some(word) = words.next() {
                if valued.contains(&word.as_str()) {
                    words.next();
                } else if !word.starts_with('-') {
                    operands.push(word.clone());
                }
            }
            match operands.as_slice() {
                [_, folder] => vec![Made::Extract(unquoted(folder))],
                _ => anywhere,
            }
        }
        "worktree" => match operands().as_slice() {
            [add, folder] | [add, folder, _] if *add == "add" => {
                vec![Made::Extract(unquoted(folder))]
            }
            _ => anywhere,
        },
        _ => anywhere,
    }
}

/// `tar` options that take a value: in a cluster, the rest of it or the next word. bsdtar's
/// `-L` and `-H` take none, so `bsdtar -x -L -C x` loses its `-C` and reads as extracted where
/// it runs: more than it covers, never less.
const TAR_VALUED: &str = "fbCgHKLNTVX";

/// `tar` long options that take the next word as their value, unless written with `=`.
const TAR_VALUE_LONG: &[&str] = &[
    "--file",
    "--directory",
    "--exclude",
    "--transform",
    "--files-from",
    "--owner",
    "--group",
    "--mode",
    "--strip-components",
    "--use-compress-program",
];

/// Where an archive `name` with `args` (quotes removed) is extracted, if it extracts one:
/// `tar x` (`-C`, `--directory`), `unzip` (`-d`), `ditto -x`, `7z x` (`-o`), `unar` (`-o`), or
/// `unrar` and `cpio -i`, read as anywhere. Listing, testing or making an archive extracts
/// nothing. None for a program that isn't one of these.
fn extracted_by(name: &str, args: &[String]) -> Option<Vec<Made>> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // A folder cigen can't place (`"$OUT"`, a glob) may be anywhere.
    let into = |dirs: Vec<String>| {
        if dirs.is_empty() {
            vec![Made::Extract(Some(String::new()))]
        } else {
            (dirs.into_iter())
                .map(|dir| Made::Extract(unquoted(&dir)))
                .collect()
        }
    };
    Some(match name {
        "tar" | "bsdtar" | "gtar" => match tar(&args) {
            Some((true, dirs)) => into(dirs),
            Some((false, _)) => Vec::new(),
            None => vec![Made::Extract(None)],
        },
        "unzip" => {
            let mut dirs = Vec::new();
            let mut words = args.iter().copied();
            while let Some(word) = words.next() {
                let Some(letters) = word.strip_prefix('-').filter(|l| !l.starts_with('-')) else {
                    continue;
                };
                if letters.contains(['l', 't', 'Z', 'p', 'c', 'v']) && !letters.contains('d') {
                    return Some(Vec::new());
                }
                if let Some(at) = letters.find('d') {
                    let rest = &letters[at + 1..];
                    match rest {
                        "" => dirs.extend(words.next().map(str::to_string)),
                        rest => dirs.push(rest.to_string()),
                    }
                }
            }
            into(dirs)
        }
        "ditto" if args.contains(&"-x") => {
            let operands: Vec<&str> = args
                .iter()
                .copied()
                .filter(|word| !word.starts_with('-'))
                .collect();
            match operands.as_slice() {
                [_, .., destination] => into(vec![destination.to_string()]),
                _ => vec![Made::Extract(None)],
            }
        }
        "7z" | "7za" | "7zz" if matches!(args.first(), Some(&("x" | "e"))) => into(
            (args.iter())
                .filter_map(|word| word.strip_prefix("-o"))
                .map(str::to_string)
                .collect(),
        ),
        "unar" => {
            let at = (args.iter()).position(|word| matches!(*word, "-o" | "-output-directory"));
            into(
                at.and_then(|at| args.get(at + 1))
                    .map(|dir| vec![dir.to_string()])
                    .unwrap_or_default(),
            )
        }
        // Adding to, listing or testing an archive.
        "7z" | "7za" | "7zz" => Vec::new(),
        "unrar" if matches!(args.first(), Some(&("x" | "e"))) => vec![Made::Extract(None)],
        "unrar" => Vec::new(),
        "cpio"
            if args.iter().any(|word| {
                *word == "--extract"
                    || word
                        .strip_prefix('-')
                        .is_some_and(|l| !l.starts_with('-') && l.contains('i'))
            }) =>
        {
            vec![Made::Extract(None)]
        }
        // Making an archive (`cpio -o`); `cpio -p` copies, and is refused (#580).
        "cpio" => Vec::new(),
        _ => return None,
    })
}

/// Whether `tar` with `args` extracts, and the folders it extracts into (`-C`, `--directory`),
/// or None where cigen can't read its options.
fn tar(args: &[&str]) -> Option<(bool, Vec<String>)> {
    let mut extract = false;
    let mut dirs = Vec::new();
    let mut words = args.iter().copied().enumerate();
    while let Some((index, word)) = words.next() {
        if let Some(long) = word.strip_prefix("--") {
            let (option, value) = long
                .split_once('=')
                .map_or((long, None), |(o, v)| (o, Some(v)));
            let option = format!("--{option}");
            if matches!(option.as_str(), "--extract" | "--get") {
                extract = true;
            }
            let value = match value {
                Some(value) => Some(value.to_string()),
                None if TAR_VALUE_LONG.contains(&option.as_str()) => {
                    Some(words.next()?.1.to_string())
                }
                None => None,
            };
            if option == "--directory" {
                dirs.push(value?);
            }
        } else if word.starts_with('-') && word.len() > 1 || index == 0 && !word.starts_with('-') {
            // A cluster (`-xzf a.tgz`, `-Cdir`), or old style as the first word (`xzf a.tgz`),
            // where each letter that takes a value takes the next word in turn.
            let old = !word.starts_with('-');
            let letters = word.trim_start_matches('-');
            for (at, letter) in letters.char_indices() {
                if letter == 'x' {
                    extract = true;
                }
                if TAR_VALUED.contains(letter) {
                    let rest = &letters[at + letter.len_utf8()..];
                    let value = if rest.is_empty() || old {
                        words.next()?.1.to_string()
                    } else {
                        rest.to_string()
                    };
                    if letter == 'C' {
                        dirs.push(value);
                    }
                    if !old {
                        break;
                    }
                }
            }
        }
    }
    Some((extract, dirs))
}

#[cfg(test)]
mod tests {
    use super::{Made, extracted};

    fn extracts(name: &str, line: &str) -> Vec<Made> {
        extracted(
            name,
            &line.split(' ').map(str::to_string).collect::<Vec<_>>(),
        )
    }

    fn into(dirs: &[&str]) -> Vec<Made> {
        dirs.iter()
            .map(|dir| Made::Extract(Some(dir.to_string())))
            .collect()
    }

    #[test]
    fn an_extraction_names_where_it_lands() {
        assert_eq!(
            extracts("tar", "xf t.tar -C x --strip-components=2"),
            into(&["x"])
        );
        assert_eq!(extracts("tar", "xCf x t.tar"), into(&["x"]));
        assert_eq!(extracts("tar", "-xzf t.tgz --directory=x"), into(&["x"]));
        assert_eq!(
            extracts("tar", "--extract --file t.tar --directory x"),
            into(&["x"])
        );
        assert_eq!(extracts("tar", "-x -f t.tar -Cx -C y"), into(&["x", "y"]));
        assert_eq!(extracts("tar", "xf t.tar"), into(&[""]));
        assert_eq!(extracts("tar", "-xf"), vec![Made::Extract(None)]);
        assert_eq!(extracts("tar", "tf t.tar"), vec![]);
        assert_eq!(extracts("tar", "-czf t.tgz a"), vec![]);
        assert_eq!(extracts("unzip", "-q t.zip -d x"), into(&["x"]));
        assert_eq!(extracts("unzip", "-qdx t.zip"), into(&["x"]));
        assert_eq!(extracts("unzip", "t.zip"), into(&[""]));
        assert_eq!(extracts("unzip", "-l t.zip"), vec![]);
        assert_eq!(extracts("ditto", "-x -k t.zip x"), into(&["x"]));
        assert_eq!(extracts("ditto", "-c -k a t.zip"), vec![]);
        assert_eq!(extracts("7z", "x t.7z -ox"), into(&["x"]));
        assert_eq!(extracts("7z", "l t.7z"), vec![]);
        assert_eq!(extracts("unar", "-o x t.rar"), into(&["x"]));
        assert_eq!(extracts("unrar", "x t.rar"), vec![Made::Extract(None)]);
        assert_eq!(extracts("cpio", "-id"), vec![Made::Extract(None)]);
        assert_eq!(extracts("cpio", "-o"), vec![]);
        assert_eq!(extracts("7z", "x t.7z -o\"out\""), into(&["out"]));
        assert_eq!(
            extracts("tar", "xf t.tar --directory=\"out\""),
            into(&["out"])
        );
        assert_eq!(
            extracts("tar", "xf t.tar -C \"$OUT\""),
            vec![Made::Extract(None)]
        );
        assert_eq!(
            extracts("tar", "xf t.tar -C \"$RUNNER_TEMP/x\""),
            into(&["~/x"])
        );
        assert_eq!(
            extracts("unzip", "t.zip -d out*"),
            vec![Made::Extract(None)]
        );
    }

    #[test]
    fn a_write_that_may_make_a_link_is_anywhere_unless_known_not_to() {
        let anywhere = vec![Made::Extract(None)];
        for (name, line) in [
            ("python3", "-m tarfile -e t.tar"),
            ("oras", "pull reg/x:1 -o out"),
            ("patch", "-p1 -i x.patch"),
            ("git", "apply x.patch"),
            ("git", "checkout main -- tools"),
            ("git", "reset --hard origin/main"),
            ("git", "pull"),
            ("git", "stash pop"),
            ("git", "restore --source=main tools"),
            ("git", "clone https://example.com/x"),
            ("scp", "host:a b"),
        ] {
            assert_eq!(extracts(name, line), anywhere, "{name} {line}");
        }
        for (name, line) in [
            ("curl", "-o x https://example.com"),
            ("sed", "-i s/a/b/ x"),
            ("gzip", "x"),
            ("install", "-m 755 a b"),
            ("git", "init"),
            ("git", "checkout -- tools"),
            ("git", "reset --hard"),
            ("git", "restore tools"),
            ("git", "submodule update --init"),
            ("git", "sparse-checkout set tools"),
            ("git", "diff --output=x.patch"),
            ("git", "mv a b"),
            ("gh", "release download v1"),
            ("cp", "-a a b"),
            ("7z", "a t.7z a"),
            ("ditto", "a b"),
        ] {
            assert_eq!(extracts(name, line), vec![], "{name} {line}");
        }
        assert_eq!(
            extracts("git", "clone --depth 1 https://example.com/x d"),
            into(&["d"])
        );
        assert_eq!(
            extracts("git", "-c a=b clone https://example.com/x d"),
            into(&["d"])
        );
        assert_eq!(extracts("git", "worktree add ../w main"), into(&["../w"]));
    }
}
