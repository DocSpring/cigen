//! Commands that fetch or install files whose names cigen can't read from the command (#512):
//! a release, run, repository, package or archive decides them. Each counts as a write within
//! its step and as an unnamed write for later steps.

use super::super::lex::Word;

/// Whether `name` with `args` downloads, checks out or installs files it names itself. A
/// subcommand counts wherever it stands, after global options and their values too
/// (`svn --username u checkout`, `hg -R r pull`, `go -C d mod vendor`, `cargo +nightly vendor`),
/// so a value spelled like one refuses more than it must, never less.
pub(in crate::inputs::paths::strict) fn fetches(name: &str, args: &[Word]) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let has = |words: &[&str]| texts.iter().any(|text| words.contains(text));
    let option = |names: &[&str]| {
        texts.iter().any(|text| {
            names.iter().any(|name| {
                text == name
                    || (name.starts_with("--") && text.starts_with(&format!("{name}=")))
                    || (!name.starts_with("--")
                        && text.starts_with(name)
                        && text.len() > name.len())
            })
        })
    };
    // A short option in a cluster (`-qt`, `-sK`).
    let short = |letter: char| {
        texts.iter().any(|text| {
            text.starts_with('-') && !text.starts_with("--") && text[1..].contains(letter)
        })
    };
    match name {
        "gh" => {
            (has(&["release", "run"]) && has(&["download"]))
                || (has(&["repo", "gist"]) && has(&["clone"]))
                || (has(&["pr"]) && has(&["checkout"]))
                || (has(&["repo"]) && has(&["fork"]) && option(&["--clone"]))
        }
        "pip" | "pip3" => {
            has(&["download"])
                || (has(&["install"])
                    && (short('t') || option(&["--target", "--prefix", "--root"])))
        }
        "aria2c" | "axel" => true,
        // A copy from a bucket into a local file or folder (#634); an upload writes nothing here.
        name if super::buckets::destinations(name, args).is_some_and(|found| !found.is_empty()) => {
            true
        }
        // Their `-o` writes the response wherever it lands (#667).
        "http" | "https" | "xh" | "xhs" => {
            option(&["--download", "--output"]) || short('d') || short('o')
        }
        // wget2 writes a file named by the URL, or `-O`'s (#667).
        "wget2" => true,
        "curl" => option(&["--config"]) || short('K'),
        "svn" => has(&["checkout", "co", "export", "update", "up", "switch", "sw"]),
        "hg" => has(&["clone", "pull", "update", "up"]),
        "cargo" => has(&["vendor"]) || (has(&["install"]) && option(&["--root"])),
        "go" => has(&["get"]) || has(&["vendor"]),
        "apt-get" | "apt" => has(&["download", "source"]),
        "cmake" => option(&["--install"]) && option(&["--prefix"]),
        "make" | "gmake" => {
            texts.iter().any(|text| text.starts_with("install"))
                && (texts.iter()).any(|text| {
                    ["DESTDIR=", "PREFIX=", "prefix="]
                        .iter()
                        .any(|start| text.starts_with(start))
                })
        }
        _ => false,
    }
}
