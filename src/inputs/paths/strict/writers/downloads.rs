//! Commands that fetch or install files whose names cigen can't read from the command (#512):
//! a release, run, repository, package or archive decides them. Each counts as a write within
//! its step and as an unnamed write for later steps.

use super::super::lex::Word;

/// Whether `name` with `args` downloads, checks out or installs files it names itself.
pub(in crate::inputs::paths::strict) fn fetches(name: &str, args: &[Word]) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let plain: Vec<&str> = (texts.iter().copied())
        .filter(|text| !text.starts_with('-') && !text.contains('='))
        .take(2)
        .collect();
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
    match (name, plain.as_slice()) {
        ("gh", ["release" | "run", "download"])
        | ("gh", ["repo" | "gist", "clone"])
        | ("gh", ["pr", "checkout"]) => true,
        ("pip" | "pip3", ["download", ..]) => true,
        ("pip" | "pip3", ["install", ..]) => option(&["-t", "--target", "--prefix", "--root"]),
        ("aria2c", _) => true,
        ("http" | "https" | "xh" | "xhs", _) => option(&["--download", "-d"]),
        ("curl", _) => option(&["-K", "--config"]),
        ("svn", ["checkout" | "co" | "export" | "update" | "up", ..]) => true,
        ("hg", ["clone" | "pull" | "update" | "up", ..]) => true,
        ("cargo", ["vendor", ..]) => true,
        ("cargo", ["install", ..]) => option(&["--root"]),
        ("go", ["get", ..]) | ("go", ["mod", "vendor" | "download" | "tidy"]) => true,
        ("apt-get" | "apt", ["download" | "source", ..]) => true,
        ("cmake", _) => option(&["--install"]) && option(&["--prefix"]),
        ("make" | "gmake", _) => {
            texts.contains(&"install")
                && (texts.iter()).any(|text| {
                    ["DESTDIR=", "PREFIX=", "prefix="]
                        .iter()
                        .any(|start| text.starts_with(start))
                })
        }
        _ => false,
    }
}
