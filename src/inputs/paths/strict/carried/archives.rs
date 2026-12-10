//! The archives a `tar` or `unzip` command reads (#579), for trusting one a same-run artifact
//! brought (`across::extracts_artifact`). `None` where cigen can't tell them all: an option
//! cluster that takes another value before `f`, a missing value, or no archive at all.

/// `tar` options in a short cluster that take a value of their own (GNU and bsdtar).
const TAR_VALUED: &str = "bCgHKLNTVX";

/// The archives `name` with `args` reads, if it's `tar` or `unzip` and cigen can tell them.
pub(super) fn archives<'a>(name: &str, args: &[&'a str]) -> Option<Vec<&'a str>> {
    match name {
        "tar" | "bsdtar" | "gtar" => tar(args),
        "unzip" => unzip(args).map(|archive| vec![archive]),
        _ => None,
    }
}

fn tar<'a>(args: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut archives = Vec::new();
    let mut words = args.iter().copied().enumerate().peekable();
    while let Some((index, word)) = words.next() {
        if let Some(value) = word.strip_prefix("--file=") {
            archives.push(value);
        } else if word == "--file" {
            archives.push(words.next()?.1);
        } else if word.starts_with("--") {
            // A long option with its value attached, or none: `--strip-components=1`.
            if !word.contains('=') && ["--directory", "--exclude", "--transform"].contains(&word) {
                words.next()?;
            }
        } else if word.starts_with('-') || index == 0 {
            // A cluster: `-xzf a.tgz`, `-xzfa.tgz`, or old style as the first word, `xzf a.tgz`.
            let letters = word.trim_start_matches('-');
            let Some(at) = letters.find('f') else {
                // A value of its own: attached (`-Cout`) or the next word (`-C out`).
                if letters.ends_with(|letter| TAR_VALUED.contains(letter)) {
                    words.next()?;
                }
                continue;
            };
            if letters[..at]
                .chars()
                .any(|letter| TAR_VALUED.contains(letter))
            {
                return None;
            }
            let attached = &letters[at + 1..];
            if attached.is_empty() || index == 0 && !word.starts_with('-') {
                if !attached.is_empty() {
                    return None;
                }
                archives.push(words.next()?.1);
            } else {
                archives.push(attached);
            }
        }
    }
    (!archives.is_empty() && !archives.contains(&"-")).then_some(archives)
}

fn unzip<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        match word {
            "-d" | "-P" => {
                words.next()?;
            }
            _ if word.starts_with('-') => {}
            _ => return Some(word),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::archives;

    #[test]
    fn every_archive_is_read() {
        for (name, args, expected) in [
            ("tar", "xzf a.tgz", Some(vec!["a.tgz"])),
            ("tar", "-xzf a.tgz", Some(vec!["a.tgz"])),
            ("tar", "-xzfa.tgz", Some(vec!["a.tgz"])),
            ("tar", "--file=a.tgz -x", Some(vec!["a.tgz"])),
            ("tar", "-x --file a.tgz", Some(vec!["a.tgz"])),
            ("tar", "-xf a.tgz -f b.tgz", Some(vec!["a.tgz", "b.tgz"])),
            ("tar", "-xzf a.tgz -C out", Some(vec!["a.tgz"])),
            ("tar", "-xCf out a.tgz", None),
            ("tar", "-xf -", None),
            ("tar", "-x", None),
            ("unzip", "-q a.zip", Some(vec!["a.zip"])),
            ("unzip", "-d out a.zip", Some(vec!["a.zip"])),
            ("unzip", "-P secret a.zip", Some(vec!["a.zip"])),
            ("unzip", "-o a.zip -d out", Some(vec!["a.zip"])),
            ("unzip", "-d", None),
        ] {
            let words: Vec<&str> = args.split(' ').collect();
            assert_eq!(archives(name, &words), expected, "{name} {args}");
        }
    }
}
