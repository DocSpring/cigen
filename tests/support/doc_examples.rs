//! Finding the YAML examples in Markdown docs, so a test can run each one through `cigen`.
//!
//! Every ```yaml block names what it is on its first line:
//!
//! - `# cigen.yml`: a whole config in the single-file layout.
//! - `# .cigen/<path>`: one file of a split config. The `.cigen/` blocks of a page build up one
//!   project, until a `# cigen.yml` block or a path that's already in it starts the next.
//! - `# fragment` or `# generated: <path>`: part of a config, or generated output. These only
//!   have to be valid YAML.
//!
//! A second line `# error: <text>` says the config must fail to generate, with `<text>` in the
//! error.
//!
//! A block in another language with a title, such as ```` ```toml title="Cargo.toml" ````, is a
//! project file: it's written into every example on its page (a module needs its project's
//! `Cargo.toml` or `package.json`).

use std::path::{Path, PathBuf};

/// One config to generate: a `cigen.yml`, or the files of a `.cigen/` directory.
#[derive(Debug, PartialEq)]
pub struct Example {
    /// `page:line` of the first block, for failure messages.
    pub origin: String,
    /// `(path, text)` for each file, with paths relative to the project root.
    pub files: Vec<(String, String)>,
    /// Text the error must contain, when the example shows a config that fails.
    pub expect_error: Option<String>,
}

/// What a page's YAML blocks hold.
#[derive(Debug, Default)]
pub struct PageExamples {
    pub examples: Vec<Example>,
    /// `(origin, text)` of blocks that only have to parse.
    pub fragments: Vec<(String, String)>,
    /// Blocks that don't say what they are.
    pub problems: Vec<String>,
}

struct Block {
    line: usize,
    text: String,
    /// A non-YAML block's `title="<path>"`: a project file.
    file: Option<String>,
}

/// `title="Cargo.toml"` in a fence's info string.
fn fence_title(info: &str) -> Option<String> {
    let rest = info.split("title=\"").nth(1)?;
    Some(rest.split('"').next()?.to_string())
}

fn yaml_blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut current: Option<Block> = None;
    for (index, line) in markdown.lines().enumerate() {
        let trimmed = line.trim_start();
        match current.as_mut() {
            Some(_) if trimmed.starts_with("```") => {
                blocks.extend(current.take());
            }
            Some(block) => {
                block.text.push_str(line);
                block.text.push('\n');
            }
            None => {
                if let Some(info) = trimmed.strip_prefix("```") {
                    let lang = info.split_whitespace().next().unwrap_or("");
                    let yaml = lang == "yaml" || lang == "yml";
                    let file = if yaml { None } else { fence_title(info) };
                    // Other untitled fences are tracked only so their contents are skipped.
                    current = Some(Block {
                        line: if yaml || file.is_some() { index + 1 } else { 0 },
                        text: String::new(),
                        file,
                    });
                }
            }
        }
    }
    blocks.into_iter().filter(|block| block.line > 0).collect()
}

/// Sorts a page's YAML blocks into configs to generate and fragments to parse.
pub fn examples_in(page: &str, markdown: &str) -> PageExamples {
    let mut found = PageExamples::default();
    let mut split: Option<Example> = None;
    let mut project_files = Vec::new();
    for block in yaml_blocks(markdown) {
        if let Some(path) = block.file {
            project_files.push((path, block.text));
            continue;
        }
        let origin = format!("{page}:{}", block.line);
        let mut lines = block.text.lines();
        let header = lines
            .next()
            .and_then(|line| line.trim().strip_prefix("# "))
            .unwrap_or("")
            .trim()
            .to_string();
        let expect_error = lines
            .next()
            .and_then(|line| line.trim().strip_prefix("# error:"))
            .map(|text| text.trim().to_string());

        if header == "cigen.yml" {
            found.examples.extend(split.take());
            found.examples.push(Example {
                origin,
                files: vec![("cigen.yml".to_string(), block.text)],
                expect_error,
            });
        } else if header.starts_with(".cigen/") {
            if split
                .as_ref()
                .is_some_and(|project| project.files.iter().any(|(path, _)| *path == header))
            {
                found.examples.extend(split.take());
            }
            let project = split.get_or_insert_with(|| Example {
                origin,
                files: Vec::new(),
                expect_error: None,
            });
            if expect_error.is_some() {
                project.expect_error = expect_error;
            }
            project.files.push((header, block.text));
        } else if header == "fragment" || header.starts_with("generated:") {
            found.fragments.push((origin, block.text));
        } else {
            found.problems.push(format!(
                "{origin}: a YAML example must start with `# cigen.yml`, `# .cigen/<path>`, \
                 `# fragment` or `# generated: <path>`"
            ));
        }
    }
    found.examples.extend(split.take());
    for example in &mut found.examples {
        example.files.extend(project_files.iter().cloned());
    }
    found
}

/// The Markdown files under `dir`, sorted.
pub fn markdown_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|entry| entry.expect("readable docs directory").into_path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    files.sort();
    files
}
