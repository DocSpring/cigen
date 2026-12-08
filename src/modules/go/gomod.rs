//! What `go.mod` and `go.work` say that the module needs: the `go` and `toolchain` lines, which
//! pick Go's version, and the folders in the repository the go command reads besides `path`:
//! the modules `go.work` uses, and the local targets of `replace` directives. Their `go.mod` and
//! `go.sum` are inputs, so a new requirement in one reruns the job.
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

/// The directives the module reads. Lines are read as the go command writes them; a directive
/// cigen doesn't need is left alone.
pub(super) fn parse(text: &str) -> Manifest {
    let mut manifest = Manifest::default();
    let mut block: Option<String> = None;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if block.is_some() && line == ")" {
            block = None;
            continue;
        }
        let (directive, rest) = match &block {
            Some(directive) => (directive.clone(), line),
            None => {
                let (directive, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                let rest = rest.trim();
                if rest == "(" {
                    block = Some(directive.to_string());
                    continue;
                }
                (directive.to_string(), rest)
            }
        };
        match directive.as_str() {
            "go" => manifest.go = Some(unquote(rest).to_string()),
            "toolchain" if unquote(rest) != "default" => {
                manifest.toolchain = Some(unquote(rest).to_string());
            }
            "use" => manifest.uses.push(unquote(rest).to_string()),
            "replace" => {
                if let Some((_, target)) = rest.split_once("=>") {
                    let target = unquote(target.split_whitespace().next().unwrap_or(""));
                    if is_local(target) {
                        manifest.replaces.push(target.to_string());
                    }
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

fn unquote(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .or_else(|| {
            text.strip_prefix('`')
                .and_then(|text| text.strip_suffix('`'))
        })
        .unwrap_or(text)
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

    #[test]
    fn a_folder_outside_the_repository_is_an_error() {
        assert_eq!(folder("go.work", ".", "./api").unwrap(), "api");
        assert_eq!(folder("app/go.mod", "app", "../lib").unwrap(), "lib");
        assert!(folder("go.mod", ".", "../elsewhere").is_err());
        assert!(folder("go.mod", ".", "/abs").is_err());
    }
}
