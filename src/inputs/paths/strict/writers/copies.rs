//! Links a step makes, named or copied (#560 review, #580). `ln -s` names its link; a copy, a
//! move or a hard link of a link makes another one (`cp -P a/b/up up4`, `mv`, `git mv`, `rsync
//! -a`, macOS's `ditto`, GNU `ln` hard-linking the link itself), whose text reads from its new
//! place. cigen can't tell here which sources are links, so it records each copy for the step
//! walk, which knows the job's links and the checkout's. An archive may hold links cigen can't
//! see (#588), so an extraction records where it lands: any path under it may go through one.

/// A link a step makes, as written from the command's directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::inputs) enum Made {
    /// A symbolic link made by name (`ln -s ../.. a/b/up`).
    Link(String),
    /// A copy, move or hard link: each source that is a link, or a folder holding one, leaves
    /// one where it lands. `onto` is the destination as a name (`cp a b` makes `b`), `into` a
    /// folder the source lands in by its own name (`cp a dir/` makes `dir/a`).
    Copy {
        sources: Vec<String>,
        onto: Option<String>,
        into: Option<String>,
    },
    /// An archive extracted into a folder (`""` for the command's own), or anywhere (`None`):
    /// any path under it may go through a link the archive held.
    Extract(Option<String>),
}

/// Short options that take a value, by program.
fn value_letters(name: &str) -> &'static str {
    match name {
        "rsync" => "efBTM",
        _ => "tS",
    }
}

/// Long options that take a value as the next word, unless written with `=`.
const VALUE_LONG: &[&str] = &[
    "--target-directory",
    "--suffix",
    "--backup-dir",
    "--temp-dir",
    "--partial-dir",
    "--compare-dest",
    "--copy-dest",
    "--link-dest",
    "--exclude",
    "--include",
    "--exclude-from",
    "--include-from",
    "--files-from",
    "--filter",
    "--rsh",
    "--chmod",
    "--chown",
    "--log-file",
    "--timeout",
];

/// What `name` (`cp`, `mv`, `rsync`, or `ln` without `-s`) with `args` copies where, or None
/// for another program or a symbolic `ln` (its text is no copy: [`super::links::made`]).
pub(super) fn copy(name: &str, args: &[String]) -> Option<Made> {
    if name == "git" {
        // `git mv`, after git's own options (any that takes a value is refused before this).
        let at = args.iter().position(|word| !word.starts_with('-'))?;
        return (args[at] == "mv")
            .then(|| copy("mv", &args[at + 1..]))
            .flatten();
    }
    if name == "ditto" {
        return ditto(args);
    }
    if !matches!(name, "cp" | "mv" | "rsync" | "ln" | "link") {
        return None;
    }
    let mut target_dir = None;
    let mut operands = Vec::new();
    let mut words = args.iter().map(|word| word.trim_matches(['"', '\'']));
    let mut options_end = false;
    while let Some(word) = words.next() {
        if options_end || !word.starts_with('-') || word == "-" {
            operands.push(word.to_string());
        } else if word == "--" {
            options_end = true;
        } else if let Some(long) = word.strip_prefix("--") {
            let (option, value) = long
                .split_once('=')
                .map_or((long, None), |(o, v)| (o, Some(v)));
            let option = format!("--{option}");
            let value = match value {
                Some(value) => Some(value.to_string()),
                None if VALUE_LONG.contains(&option.as_str()) => words.next().map(str::to_string),
                None => None,
            };
            if option == "--target-directory" {
                target_dir = value;
            } else if option == "--symbolic" && name == "ln" {
                return None;
            }
        } else {
            let letters = &word[1..];
            for (at, letter) in letters.char_indices() {
                if letter == 's' && name == "ln" {
                    return None;
                }
                if value_letters(name).contains(letter) {
                    let rest = &letters[at + letter.len_utf8()..];
                    let value = if rest.is_empty() {
                        words.next().map(str::to_string)
                    } else {
                        Some(rest.to_string())
                    };
                    if letter == 't' && name != "rsync" {
                        target_dir = value;
                    }
                    break;
                }
            }
        }
    }
    // A remote rsync path (`host:dir`) is no file here: a copy to one makes nothing here.
    let remote = |operand: &String| {
        operand
            .split_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
    };
    if target_dir.is_none() && operands.last().is_some_and(remote) {
        return None;
    }
    operands.retain(|operand| !remote(operand));
    let made = match (target_dir, operands.as_slice()) {
        (Some(dir), sources) => Made::Copy {
            sources: sources.to_vec(),
            onto: None,
            into: Some(dir),
        },
        (None, []) => return None,
        // `ln x` links `x` here by its own name; a lone `cp` or `mv` operand copies nothing.
        (None, [source]) if name == "ln" => Made::Copy {
            sources: vec![source.clone()],
            onto: None,
            into: Some(String::new()),
        },
        (None, [_]) => return None,
        (None, [sources @ .., destination]) => Made::Copy {
            sources: sources.to_vec(),
            onto: Some(destination.clone()),
            into: Some(destination.clone()),
        },
    };
    Some(made)
}

/// macOS's `ditto`: a copy of each source's contents into the destination (`ditto a/b x` makes
/// `x/up` of `a/b/up`), or of each source by name with `--keepParent`. `-c` makes an archive,
/// and `-x` extracts one (see [`extracted`]).
fn ditto(args: &[String]) -> Option<Made> {
    let mut operands = Vec::new();
    let mut keep_parent = false;
    let mut words = args.iter().map(|word| word.trim_matches(['"', '\'']));
    while let Some(word) = words.next() {
        match word {
            "--keepParent" => keep_parent = true,
            "--bom" | "--arch" => {
                words.next();
            }
            "-c" | "-x" => return None,
            word if word.starts_with('-') => {}
            word => operands.push(word.to_string()),
        }
    }
    let (destination, sources) = operands.split_last()?;
    if sources.is_empty() {
        return None;
    }
    Some(if keep_parent {
        Made::Copy {
            sources: sources.to_vec(),
            onto: None,
            into: Some(destination.clone()),
        }
    } else {
        Made::Copy {
            sources: sources.to_vec(),
            onto: Some(destination.clone()),
            into: None,
        }
    })
}

/// `tar` options that take a value: in a cluster, the rest of it or the next word.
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

/// Where an archive `name` with `args` is extracted, if it extracts one: `tar x` (`-C`,
/// `--directory`), `unzip` (`-d`), `ditto -x`, `7z x` (`-o`), `unar` (`-o`), or `unrar` and
/// `cpio -i`, read as anywhere. Listing, testing or making an archive extracts nothing.
pub(super) fn extracted(name: &str, args: &[String]) -> Vec<Made> {
    let args: Vec<&str> = args
        .iter()
        .map(|word| word.trim_matches(['"', '\'']))
        .collect();
    let into = |dirs: Vec<String>| {
        if dirs.is_empty() {
            vec![Made::Extract(Some(String::new()))]
        } else {
            dirs.into_iter()
                .map(|dir| Made::Extract(Some(dir)))
                .collect()
        }
    };
    match name {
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
                    return Vec::new();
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
        "unrar" if matches!(args.first(), Some(&("x" | "e"))) => vec![Made::Extract(None)],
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
        _ => Vec::new(),
    }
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
    use super::{Made, copy, extracted};

    fn of(name: &str, line: &str) -> Option<Made> {
        copy(
            name,
            &line.split(' ').map(str::to_string).collect::<Vec<_>>(),
        )
    }

    fn made(sources: &[&str], onto: Option<&str>, into: Option<&str>) -> Option<Made> {
        Some(Made::Copy {
            sources: sources.iter().map(|s| s.to_string()).collect(),
            onto: onto.map(str::to_string),
            into: into.map(str::to_string),
        })
    }

    #[test]
    fn a_copy_names_its_sources_and_where_they_land() {
        assert_eq!(
            of("cp", "-P a/b/up up4"),
            made(&["a/b/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(
            of("cp", "-a -t dist a/up b"),
            made(&["a/up", "b"], None, Some("dist"))
        );
        assert_eq!(
            of("mv", "--target-directory=dist a/up"),
            made(&["a/up"], None, Some("dist"))
        );
        assert_eq!(
            of("mv", "-S .bak a/up up4"),
            made(&["a/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(
            of("rsync", "-a -e ssh a/ host:b"),
            None,
            "only a remote destination"
        );
        assert_eq!(
            of("rsync", "-a --exclude x a/ b"),
            made(&["a/"], Some("b"), Some("b"))
        );
        assert_eq!(
            of("ln", "a/b/up up5"),
            made(&["a/b/up"], Some("up5"), Some("up5"))
        );
        assert_eq!(of("ln", "a/b/up"), made(&["a/b/up"], None, Some("")));
        assert_eq!(
            of("ln", "-s ../.. up"),
            None,
            "a symbolic link is named, not copied"
        );
        assert_eq!(of("tar", "-cf x.tar a"), None);
        assert_eq!(
            of("git", "mv a/b/up up4"),
            made(&["a/b/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(of("git", "--no-pager status"), None);
        assert_eq!(of("ditto", "-V a/b x"), made(&["a/b"], Some("x"), None));
        assert_eq!(
            of("ditto", "--keepParent a/b x"),
            made(&["a/b"], None, Some("x"))
        );
        assert_eq!(of("ditto", "-c -k a out.zip"), None);
    }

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
    }
}
