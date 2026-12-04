//! Reading a config in either layout into one document.
//!
//! `cigen.yml` is the whole document. `.cigen/` is the same document split into files:
//!
//! - `config.yml` and `config/*.yml`: the top level
//! - `commands/<name>.yml`: `commands.<name>`
//! - `workflows/<name>.yml` or `workflows/<name>/config.yml`: `workflows.<name>`
//! - `workflows/<name>/jobs/<path>.yml`: `workflows.<name>.jobs.<path>` (nested directories make
//!   ids like `build/compile`)
//!
//! Every key may be defined in one place only.

use super::code::ErrorCode;
use super::error::ConfigError;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, ConfigError>;

/// A config document and where each part of it came from.
pub struct Document {
    pub root: Mapping,
    sources: BTreeMap<Vec<String>, PathBuf>,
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

    /// An error about the value at `path`, in the file that defined it.
    pub fn error_at<S: AsRef<str>>(
        &self,
        code: ErrorCode,
        path: &[S],
        message: impl Into<String>,
    ) -> ConfigError {
        let refs: Vec<&str> = path.iter().map(AsRef::as_ref).collect();
        ConfigError::new(code, message)
            .in_file(self.source(&refs))
            .at(path)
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
        Ok(Document { root, sources })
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
    };
    merge_top_level(&mut document, &config_file)?;
    for fragment in yaml_files(&dir.join("config"))? {
        merge_top_level(&mut document, &fragment)?;
    }
    for file in yaml_files(&dir.join("commands"))? {
        let name = stem(&file)?;
        document.insert(&path(&["commands", &name]), read_value(&file)?, &file)?;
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
    Ok(document)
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

fn read_value(file: &Path) -> Result<Value> {
    let text = fs::read_to_string(file).map_err(|error| {
        ConfigError::new(ErrorCode::Unreadable, format!("can't read it: {error}")).in_file(file)
    })?;
    Ok(match parse_yaml(&text, file)? {
        Value::Null => Value::Mapping(Mapping::new()),
        other => other,
    })
}

fn parse_yaml(text: &str, file: &Path) -> Result<Value> {
    let value = serde_yaml::from_str(text).map_err(|error| {
        let mut config_error =
            ConfigError::new(ErrorCode::InvalidYaml, format!("invalid YAML: {error}"))
                .in_file(file);
        if let Some(location) = error.location() {
            config_error = config_error.on_line(location.line());
        }
        config_error
    })?;
    if let Some(found) = super::matrix_values::first_rewritten(text) {
        return Err(
            ConfigError::new(ErrorCode::MatrixValueRewritten, found.message)
                .in_file(file)
                .on_line(found.line)
                .suggest(found.suggestion),
        );
    }
    Ok(value)
}

fn not_a_mapping(file: &Path) -> ConfigError {
    ConfigError::new(ErrorCode::NotAMapping, "must be a YAML mapping")
        .in_file(file)
        .suggest("Write `key: value` pairs at the top of the file.")
}

fn read_mapping(file: &Path) -> Result<Mapping> {
    match read_value(file)? {
        Value::Mapping(map) => Ok(map),
        _ => Err(not_a_mapping(file)),
    }
}

fn key_string(key: &Value) -> Result<String> {
    key.as_str().map(str::to_string).ok_or_else(|| {
        ConfigError::new(
            ErrorCode::NonStringKey,
            format!("config keys must be strings, found {key:?}"),
        )
    })
}

fn is_yaml(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("yml" | "yaml")
    )
}

fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let read_error = |error: std::io::Error| {
        ConfigError::new(ErrorCode::Unreadable, format!("can't read it: {error}")).in_file(dir)
    };
    let mut entries = fs::read_dir(dir)
        .map_err(read_error)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(read_error)?;
    entries.sort();
    Ok(entries)
}

fn yaml_files(dir: &Path) -> Result<Vec<PathBuf>> {
    Ok(sorted_entries(dir)?
        .into_iter()
        .filter(|path| path.is_file() && is_yaml(path))
        .collect())
}

fn file_name(path: &Path) -> Result<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or_else(|| {
            ConfigError::new(ErrorCode::InvalidFileName, "the name isn't valid UTF-8").in_file(path)
        })
}

fn stem(path: &Path) -> Result<String> {
    path.file_stem()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or_else(|| {
            ConfigError::new(ErrorCode::InvalidFileName, "the name isn't valid UTF-8").in_file(path)
        })
}
