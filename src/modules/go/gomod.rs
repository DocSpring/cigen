//! What `go.mod` and `go.work` say that the module needs: the `go` and `toolchain` lines, which
//! pick Go's version, and the folders in the repository the go command reads besides `path`:
//! the modules `go.work` uses, and the local targets of `replace` directives. Their `go.mod` and
//! `go.sum` are inputs, so a new requirement in one reruns the job.
use super::lex::{self, Token};
use crate::modules::paths;
use anyhow::{Result, bail};
use std::path::Path;

/// One `go.mod` or `go.work`.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Manifest {
    /// The `go` line's version (`1.22`, `1.22.3`).
    pub go: Option<String>,
    /// The `toolchain` line's name (`go1.23.4`), unless it's `default`.
    pub toolchain: Option<String>,
    /// `use` directives' folders, as written (`go.work`).
    pub uses: Vec<String>,
    /// The local targets of `replace` directives (`=> ../lib`), as written.
    pub replaces: Vec<String>,
}

/// `file` parsed, or `None` if the project doesn't have it.
pub(super) fn read(root: &Path, file: &str) -> Result<Option<Manifest>> {
    Ok(crate::tree::read_to_string(root, Path::new(file))?.map(|text| parse(&text)))
}

/// The directives the module reads, from the lines of tokens the go command's lexer would make
/// ([`super::lex`]). A line ending in `(` opens a block of the directive it starts with, closed
/// by a line starting with `)`; a directive cigen doesn't need is left alone.
pub(super) fn parse(text: &str) -> Manifest {
    let mut manifest = Manifest::default();
    let mut block: Option<String> = None;
    for line in lex::lines(text) {
        if block.is_some() {
            if line[0].is(')') {
                block = None;
                continue;
            }
        } else if line.len() >= 2 && line[line.len() - 1].is('(') {
            block = line[0].text().map(str::to_string);
            continue;
        }
        let (directive, args) = match &block {
            Some(directive) => (directive.as_str(), &line[..]),
            None => match line[0].text() {
                Some(directive) => (directive, &line[1..]),
                None => continue,
            },
        };
        // Every argument a word or a string: a `(` in the middle of a line is an error to the
        // go command.
        let Some(args) = args.iter().map(Token::text).collect::<Option<Vec<_>>>() else {
            continue;
        };
        match (directive, args.as_slice()) {
            ("go", [version]) => manifest.go = Some(version.to_string()),
            ("toolchain", [name]) if *name != "default" => {
                manifest.toolchain = Some(name.to_string());
            }
            ("use", [folder]) => manifest.uses.push(folder.to_string()),
            ("replace", args) => {
                if let Some(arrow) = args.iter().position(|arg| *arg == "=>")
                    && let [target] = &args[arrow + 1..]
                    && is_local(target)
                {
                    manifest.replaces.push(target.to_string());
                }
            }
            _ => {}
        }
    }
    manifest
}

/// A replacement that's a folder rather than a module path: it starts with `./`, `../` or `/`,
/// as the go command reads it.
fn is_local(target: &str) -> bool {
    target.starts_with("./")
        || target.starts_with("../")
        || target.starts_with('/')
        || target == "."
        || target == ".."
}

/// The folder, relative to the project root, that `folder` in `file` (in `dir`) names.
pub(super) fn folder(file: &str, dir: &str, folder: &str) -> Result<String> {
    let Some(resolved) = paths::relative(dir, folder) else {
        bail!(
            "`{file}` names the folder `{folder}`, outside the repository, so cigen can't hash it; move it into the repository"
        );
    };
    if resolved.contains(['*', '?', '[', '{', '!', '\\', '\'']) {
        bail!(
            "`{file}` names the folder `{resolved}`, whose name would read as a pattern in the job's inputs; rename the folder"
        );
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_go_and_toolchain_lines() {
        let manifest =
            parse("module example.com/app\n\ngo 1.22.3\n\ntoolchain go1.23.1 // pinned\n");
        assert_eq!(manifest.go.as_deref(), Some("1.22.3"));
        assert_eq!(manifest.toolchain.as_deref(), Some("go1.23.1"));
        assert_eq!(parse("go 1.22\n").go.as_deref(), Some("1.22"));
        assert_eq!(parse("go 1.22\ntoolchain default\n").toolchain, None);
        assert_eq!(parse("module x\n").go, None);
    }

    #[test]
    fn uses_and_local_replacements() {
        let work = parse("go 1.23.0\n\nuse (\n\t./api\n\t\"./lib\" // shared\n)\nuse ./tools\n");
        assert_eq!(work.uses, ["./api", "./lib", "./tools"]);
        let module = parse(
            "module x\n\nrequire (\n\texample.com/a v1.0.0\n)\n\nreplace example.com/a => ../a\nreplace (\n\texample.com/b v1.2.0 => ./third_party/b\n\texample.com/c => example.com/fork v1.0.0\n)\n",
        );
        assert_eq!(module.replaces, ["../a", "./third_party/b"]);
        assert!(module.uses.is_empty());
    }

    /// The go command reads `replace(` and `use(` as the directive and a `(` (#483 review).
    #[test]
    fn a_block_opened_without_a_space() {
        let module = parse(
            "module x\n\nrequire(\n\texample.com/a v1.0.0\n)\n\nreplace(\n\texample.com/a => ./lib\n)\n",
        );
        assert_eq!(module.replaces, ["./lib"]);
        let work = parse("go 1.23.0\n\nuse(\n\t.\n\t./tools\n)\n");
        assert_eq!(work.uses, [".", "./tools"]);
        let work = parse("go 1.23.0\nuse(./one)\nexclude(\n\tuse v1\n)\nuse ./two\n");
        assert_eq!(work.uses, ["./two"]);
    }

    #[test]
    fn a_quoted_folder_keeps_its_slashes_and_spaces() {
        let work = parse("use \"./a//b\" // c\nuse `./c d`\n");
        assert_eq!(work.uses, ["./a//b", "./c d"]);
        let module = parse("replace x => \"./third party\" // vendored\n");
        assert_eq!(module.replaces, ["./third party"]);
    }

    #[test]
    fn a_folder_outside_the_repository_is_an_error() {
        assert_eq!(folder("go.work", ".", "./api").unwrap(), "api");
        assert_eq!(folder("app/go.mod", "app", "../lib").unwrap(), "lib");
        assert!(folder("go.mod", ".", "../elsewhere").is_err());
        assert!(folder("go.mod", ".", "/abs").is_err());
    }
}
