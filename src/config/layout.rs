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

use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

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

    /// `file (at a.b.c)`, for error messages.
    pub fn describe(&self, path: &[&str]) -> String {
        format!("{} (at {})", self.source(path).display(), path.join("."))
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
                _ => bail!(
                    "{} sets `{}` to a value that isn't a mapping, but {} adds to it",
                    self.sources
                        .get(&path[..=depth])
                        .map_or_else(|| "a file".to_string(), |p| p.display().to_string()),
                    path[..=depth].join("."),
                    file.display()
                ),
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

    fn conflict(&self, path: &[String], file: &Path) -> anyhow::Error {
        let refs: Vec<&str> = path.iter().map(String::as_str).collect();
        anyhow::anyhow!(
            "`{}` is defined in both {} and {}. Keep one of them.",
            path.join("."),
            self.source(&refs).display(),
            file.display()
        )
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
    let root =
        match serde_yaml::from_str::<Value>(text).with_context(|| format!("parsing {label}"))? {
            Value::Mapping(map) => map,
            Value::Null => Mapping::new(),
            _ => bail!("{label} must be a YAML mapping"),
        };
    Ok(Document {
        root,
        sources: BTreeMap::from([(Vec::new(), PathBuf::from(label))]),
    })
}

fn read_directory(dir: &Path) -> Result<Document> {
    let config_file = dir.join("config.yml");
    if !config_file.is_file() {
        bail!(
            "{} has no config.yml. A .cigen/ directory needs one, with at least `provider:`.",
            dir.display()
        );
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
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|entry| entry.into_path())
        .filter(|path| path.is_file() && is_yaml(path))
        .collect();
    files.sort();
    for file in files {
        let relative = file.strip_prefix(jobs_dir)?.with_extension("");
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
    let text = fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let value: Value =
        serde_yaml::from_str(&text).with_context(|| format!("parsing {}", file.display()))?;
    Ok(match value {
        Value::Null => Value::Mapping(Mapping::new()),
        other => other,
    })
}

fn read_mapping(file: &Path) -> Result<Mapping> {
    match read_value(file)? {
        Value::Mapping(map) => Ok(map),
        _ => bail!("{} must be a YAML mapping", file.display()),
    }
}

fn key_string(key: &Value) -> Result<String> {
    key.as_str()
        .map(str::to_string)
        .with_context(|| format!("config keys must be strings, found {key:?}"))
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
    let mut entries = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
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
        .with_context(|| format!("invalid name: {}", path.display()))
}

fn stem(path: &Path) -> Result<String> {
    path.file_stem()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .with_context(|| format!("invalid name: {}", path.display()))
}
