//! Reading a config in either layout into one document.
//!
//! `cigen.yml` is the whole document. `.cigen/` is the same document split into files:
//!
//! - `config.yml` and `config/*.yml`: the top level
//! - `commands/<name>.yml`: `commands.<name>`
//! - `templates/<name>.yml`: `templates.<name>`
//! - `workflows/<name>.yml` or `workflows/<name>/config.yml`: `workflows.<name>`
//! - `workflows/<name>/jobs/<path>.yml`: `workflows.<name>.jobs.<path>` (nested directories make
//!   ids like `build/compile`)
//!
//! Every key may be defined in one place only.

use super::code::ErrorCode;
use super::error::ConfigError;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod files;

pub(super) use files::parse_yaml;
use files::*;

type Result<T> = std::result::Result<T, ConfigError>;

/// A config document and where each part of it came from.
pub struct Document {
    pub root: Mapping,
    sources: BTreeMap<Vec<String>, PathBuf>,
    /// The line of each key a `.star` file registered (its `cigen.*` call), 1-based
    lines: BTreeMap<Vec<String>, usize>,
    /// What the `.star` files read to build their config (empty without them)
    pub star_reads: super::starlark::Reads,
    /// The directory a split config was read from (`.cigen/`); `None` for a single file.
    pub directory: Option<PathBuf>,
}

impl Document {
    /// The file that defined the value at `path`, or the nearest enclosing value.
    pub fn source(&self, path: &[&str]) -> &Path {
        let mut path: Vec<String> = path.iter().map(|s| s.to_string()).collect();
        loop {
            if let Some(file) = self.sources.get(&path) {
                return file;
            }
            if path.pop().is_none() {
                unreachable!("the document root always has a source");
            }
        }
    }

    /// The line that defined the value at `path`, or the nearest enclosing value, when a `.star`
    /// file defined it; `None` for YAML.
    pub fn line(&self, path: &[&str]) -> Option<usize> {
        let mut path: Vec<String> = path.iter().map(|s| s.to_string()).collect();
        loop {
            if self.sources.contains_key(&path) {
                return self.lines.get(&path).copied();
            }
            path.pop()?;
        }
    }

    /// An error about the value at `path`, in the file (and for a `.star`, the line) that
    /// defined it.
    pub fn error_at<S: AsRef<str>>(
        &self,
        code: ErrorCode,
        path: &[S],
        message: impl Into<String>,
    ) -> ConfigError {
        let refs: Vec<&str> = path.iter().map(AsRef::as_ref).collect();
        let error = ConfigError::new(code, message)
            .in_file(self.source(&refs))
            .at(path);
        match self.line(&refs) {
            Some(line) => error.on_line(line),
            None => error,
        }
    }

    /// [`Self::insert`] for a value a `.star` file registered at `line` of `file`: the same
    /// rule, so a key YAML defines can't be defined again. With `whole`, the key itself (a job,
    /// command or template) mustn't exist yet, rather than merging its keys into one that does.
    fn insert_from_code(
        &mut self,
        path: &[String],
        value: Value,
        file: &Path,
        line: Option<usize>,
        whole: bool,
    ) -> Result<()> {
        if whole && self.sources.contains_key(path) {
            let error = self.conflict(path, file);
            return Err(match line {
                Some(line) => error.on_line(line),
                None => error,
            });
        }
        self.insert(path, value, file).map_err(|error| match line {
            Some(line) if error.file.as_deref() == Some(file) => error.on_line(line),
            _ => error,
        })?;
        if let Some(line) = line {
            // The key itself, or each key it added to a mapping YAML defined.
            let added: Vec<Vec<String>> = self
                .sources
                .range(path.to_vec()..)
                .take_while(|(key, _)| key.starts_with(path))
                .filter(|(key, source)| source.as_path() == file && !self.lines.contains_key(*key))
                .map(|(key, _)| key.clone())
                .collect();
            for key in added {
                self.lines.insert(key, line);
            }
        }
        Ok(())
    }

    fn insert(&mut self, path: &[String], value: Value, file: &Path) -> Result<()> {
        let (last, parents) = path.split_last().expect("insert needs a key");
        let mut map = &mut self.root;
        for (depth, key) in parents.iter().enumerate() {
            let entry = map
                .entry(Value::String(key.clone()))
                .or_insert_with(|| Value::Mapping(Mapping::new()));
            map = match entry {
                Value::Mapping(inner) => inner,
                _ => {
                    let mut error = ConfigError::new(
                        ErrorCode::NotAMapping,
                        format!(
                            "`{}` isn't a mapping, but {} adds keys to it",
                            path[..=depth].join("."),
                            file.display()
                        ),
                    )
                    .at(&path[..=depth])
                    .suggest("Make it a mapping, or define it in one file.");
                    if let Some(source) = self.sources.get(&path[..=depth]) {
                        error = error.in_file(source);
                    }
                    return Err(error);
                }
            };
        }
        let key = Value::String(last.clone());
        match (map.get_mut(&key), value) {
            (None, value) => {
                map.insert(key, value);
            }
            (Some(Value::Mapping(existing)), Value::Mapping(incoming)) => {
                let existing_keys: Vec<Value> = existing.keys().cloned().collect();
                for (child, child_value) in incoming {
                    if existing_keys.contains(&child) {
                        let mut child_path = path.to_vec();
                        child_path.push(key_string(&child)?);
                        return Err(self.conflict(&child_path, file));
                    }
                    let child_name = key_string(&child)?;
                    existing.insert(child, child_value);
                    let mut child_path = path.to_vec();
                    child_path.push(child_name);
                    self.sources.insert(child_path, file.to_path_buf());
                }
                return Ok(());
            }
            (Some(_), _) => return Err(self.conflict(path, file)),
        }
        self.sources.insert(path.to_vec(), file.to_path_buf());
        Ok(())
    }

    fn conflict(&self, path: &[String], file: &Path) -> ConfigError {
        let refs: Vec<&str> = path.iter().map(String::as_str).collect();
        ConfigError::new(
            ErrorCode::DefinedTwice,
            format!(
                "`{}` is defined in both {} and {}",
                path.join("."),
                self.source(&refs).display(),
                file.display()
            ),
        )
        .in_file(file)
        .at(path)
        .suggest("Keep one of them.")
    }
}

/// Reads a `cigen.yml` file or a `.cigen/` directory.
pub fn read(path: &Path) -> Result<Document> {
    if path.is_dir() {
        read_directory(path)
    } else {
        let root = read_mapping(path)?;
        let mut sources = BTreeMap::new();
        sources.insert(Vec::new(), path.to_path_buf());
        Ok(Document {
            root,
            sources,
            lines: BTreeMap::new(),
            star_reads: Default::default(),
            directory: None,
        })
    }
}

/// Parses a whole document from text, as if it were a `cigen.yml` named `label`.
pub fn parse(text: &str, label: &str) -> Result<Document> {
    let label_path = Path::new(label);
    let root = match parse_yaml(text, label_path)? {
        Value::Mapping(map) => map,
        Value::Null => Mapping::new(),
        _ => return Err(not_a_mapping(label_path)),
    };
    Ok(Document {
        root,
        sources: BTreeMap::from([(Vec::new(), PathBuf::from(label))]),
        lines: BTreeMap::new(),
        star_reads: Default::default(),
        directory: None,
    })
}

fn read_directory(dir: &Path) -> Result<Document> {
    let config_file = dir.join("config.yml");
    if !config_file.is_file() {
        return Err(ConfigError::new(
            ErrorCode::MissingConfigFile,
            format!("{} has no config.yml", dir.display()),
        )
        .in_file(dir)
        .suggest("A .cigen/ directory needs a config.yml, with at least `provider:`."));
    }
    let mut document = Document {
        root: Mapping::new(),
        sources: BTreeMap::from([(Vec::new(), config_file.clone())]),
        lines: BTreeMap::new(),
        star_reads: Default::default(),
        directory: Some(dir.to_path_buf()),
    };
    merge_top_level(&mut document, &config_file)?;
    for fragment in yaml_files(&dir.join("config"))? {
        merge_top_level(&mut document, &fragment)?;
    }
    for file in yaml_files(&dir.join("commands"))? {
        let name = stem(&file)?;
        document.insert(&path(&["commands", &name]), read_value(&file)?, &file)?;
    }
    for file in yaml_files(&dir.join("templates"))? {
        let name = stem(&file)?;
        document.insert(&path(&["templates", &name]), read_value(&file)?, &file)?;
    }

    let workflows_dir = dir.join("workflows");
    for entry in sorted_entries(&workflows_dir)? {
        if entry.is_dir() {
            let name = file_name(&entry)?;
            for candidate in ["config.yml", "config.yaml"] {
                let file = entry.join(candidate);
                if file.is_file() {
                    document.insert(&path(&["workflows", &name]), read_value(&file)?, &file)?;
                }
            }
            read_jobs(&mut document, &name, &entry.join("jobs"))?;
        } else if is_yaml(&entry) {
            let name = stem(&entry)?;
            document.insert(&path(&["workflows", &name]), read_value(&entry)?, &entry)?;
        }
    }
    let evaluation = super::starlark::evaluate(dir)?;
    for registration in evaluation.registrations {
        insert_registration(&mut document, registration)?;
    }
    document.star_reads = evaluation.reads;
    Ok(document)
}

/// A value a `.star` file registered, inserted where YAML's would be. A workflow's keys may join
/// the ones its YAML sets; a job, command or template is whole, so YAML and a `.star` file both
/// defining one is DefinedTwice.
fn insert_registration(
    document: &mut Document,
    registration: super::starlark::Registration,
) -> Result<()> {
    let super::starlark::Registration {
        path,
        value,
        file,
        line,
    } = registration;
    let whole = !(path.len() == 2 && path[0] == "workflows");
    document.insert_from_code(&path, value, &file, line, whole)
}

fn merge_top_level(document: &mut Document, file: &Path) -> Result<()> {
    for (key, value) in read_mapping(file)? {
        document.insert(&[key_string(&key)?], value, file)?;
    }
    Ok(())
}

fn read_jobs(document: &mut Document, workflow: &str, jobs_dir: &Path) -> Result<()> {
    if !jobs_dir.is_dir() {
        return Ok(());
    }
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(jobs_dir)
        .into_iter()
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|error| {
            ConfigError::new(
                ErrorCode::Unreadable,
                format!("reading {}: {error}", jobs_dir.display()),
            )
        })?
        .into_iter()
        .map(|entry| entry.into_path())
        .filter(|path| path.is_file() && is_yaml(path))
        .collect();
    files.sort();
    for file in files {
        let relative = file
            .strip_prefix(jobs_dir)
            .expect("walkdir yields paths inside its root")
            .with_extension("");
        let id = relative.to_string_lossy().replace('\\', "/");
        let value = read_value(&file)?;
        document.insert(&path(&["workflows", workflow, "jobs", &id]), value, &file)?;
    }
    Ok(())
}

fn path(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}
