//! Reading the files of a config: YAML values and mappings, names, and directory listings.

use super::Result;
use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use serde_yaml::{Mapping, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn read_value(file: &Path) -> Result<Value> {
    let text = fs::read_to_string(file).map_err(|error| {
        ConfigError::new(ErrorCode::Unreadable, format!("can't read it: {error}")).in_file(file)
    })?;
    Ok(match parse_yaml(&text, file)? {
        Value::Null => Value::Mapping(Mapping::new()),
        other => other,
    })
}

pub(in crate::config) fn parse_yaml(text: &str, file: &Path) -> Result<Value> {
    let value = serde_yaml::from_str(text).map_err(|error| {
        let mut config_error =
            ConfigError::new(ErrorCode::InvalidYaml, format!("invalid YAML: {error}"))
                .in_file(file);
        if let Some(location) = error.location() {
            config_error = config_error.on_line(location.line());
        }
        config_error
    })?;
    if let Some(found) = crate::config::matrix_values::first_rewritten(text) {
        return Err(
            ConfigError::new(ErrorCode::MatrixValueRewritten, found.message)
                .in_file(file)
                .on_line(found.line)
                .suggest(found.suggestion),
        );
    }
    Ok(value)
}

pub(super) fn not_a_mapping(file: &Path) -> ConfigError {
    ConfigError::new(ErrorCode::NotAMapping, "must be a YAML mapping")
        .in_file(file)
        .suggest("Write `key: value` pairs at the top of the file.")
}

pub(super) fn read_mapping(file: &Path) -> Result<Mapping> {
    match read_value(file)? {
        Value::Mapping(map) => Ok(map),
        _ => Err(not_a_mapping(file)),
    }
}

pub(super) fn key_string(key: &Value) -> Result<String> {
    key.as_str().map(str::to_string).ok_or_else(|| {
        ConfigError::new(
            ErrorCode::NonStringKey,
            format!("config keys must be strings, found {key:?}"),
        )
    })
}

pub(super) fn is_yaml(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("yml" | "yaml")
    )
}

pub(super) fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>> {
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

pub(super) fn yaml_files(dir: &Path) -> Result<Vec<PathBuf>> {
    Ok(sorted_entries(dir)?
        .into_iter()
        .filter(|path| path.is_file() && is_yaml(path))
        .collect())
}

pub(super) fn file_name(path: &Path) -> Result<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or_else(|| {
            ConfigError::new(ErrorCode::InvalidFileName, "the name isn't valid UTF-8").in_file(path)
        })
}

pub(super) fn stem(path: &Path) -> Result<String> {
    path.file_stem()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or_else(|| {
            ConfigError::new(ErrorCode::InvalidFileName, "the name isn't valid UTF-8").in_file(path)
        })
}
