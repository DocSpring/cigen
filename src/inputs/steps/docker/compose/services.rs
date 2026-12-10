//! The project paths a compose file gives its services: bind-mount sources (`./db:/data`, or the
//! long form's `type: bind` with `source`), build contexts and their Dockerfiles, `env_file`s,
//! and the `file` of top-level `configs` and `secrets`. Each as written, relative to the project
//! directory; one from `/` or `~` is outside the project. Named volumes, tmpfs and images hold
//! nothing of the commit's, so they're left out.

use serde_yaml::Value;

/// Why a compose file can't be followed, for the job's note.
type Why = String;

/// Every project path `document` gives a service, or why cigen can't tell.
pub(super) fn sources(document: &Value) -> Result<Vec<String>, Why> {
    if document.get("include").is_some() {
        return Err("`include`, other compose files cigen doesn't read".to_string());
    }
    let mut found = Vec::new();
    if let Some(services) = document.get("services").and_then(Value::as_mapping) {
        for (name, service) in services {
            let name = name.as_str().unwrap_or_default();
            if service.get("extends").is_some() {
                return Err(format!(
                    "service `{name}` `extends` another, which cigen doesn't follow"
                ));
            }
            volumes(name, service.get("volumes"), &mut found)?;
            build(name, service.get("build"), &mut found)?;
            env_files(service.get("env_file"), &mut found);
        }
    }
    for key in ["configs", "secrets"] {
        let Some(entries) = document.get(key).and_then(Value::as_mapping) else {
            continue;
        };
        for entry in entries.values() {
            if let Some(file) = entry.get("file").and_then(Value::as_str) {
                found.push(file.to_string());
            }
        }
    }
    if let Some(variable) = found.iter().find(|path| path.contains(['$', '`'])) {
        return Err(format!(
            "`{variable}`, a path with a variable cigen can't fill in"
        ));
    }
    Ok(found)
}

/// A service's bind-mount sources.
fn volumes(service: &str, volumes: Option<&Value>, found: &mut Vec<String>) -> Result<(), Why> {
    let Some(volumes) = volumes else {
        return Ok(());
    };
    let Some(volumes) = volumes.as_sequence() else {
        return Err(format!(
            "service `{service}`'s `volumes`, which isn't a list"
        ));
    };
    for volume in volumes {
        match volume {
            Value::String(spec) => {
                // `source:target[:mode]`; only a target is an anonymous volume.
                let Some((source, _)) = spec.split_once(':') else {
                    continue;
                };
                // A source that isn't a path (`data:/var/lib/db`) is a named volume.
                if source.starts_with(['.', '/', '~', '$']) {
                    found.push(source.to_string());
                }
            }
            Value::Mapping(_) => {
                if volume.get("type").and_then(Value::as_str) == Some("bind") {
                    match volume.get("source").and_then(Value::as_str) {
                        Some(source) => found.push(source.to_string()),
                        None => {
                            return Err(format!(
                                "service `{service}` has a bind mount with no `source`"
                            ));
                        }
                    }
                }
            }
            _ => return Err(format!("service `{service}` has a volume cigen can't read")),
        }
    }
    Ok(())
}

/// A service's build context and Dockerfile: compose builds an image it doesn't have.
fn build(service: &str, build: Option<&Value>, found: &mut Vec<String>) -> Result<(), Why> {
    let (context, dockerfile) = match build {
        None => return Ok(()),
        Some(Value::String(context)) => (context.as_str(), None),
        Some(build @ Value::Mapping(_)) => {
            if build.get("additional_contexts").is_some() {
                return Err(format!(
                    "service `{service}`'s `additional_contexts`, which cigen doesn't follow"
                ));
            }
            (
                build.get("context").and_then(Value::as_str).unwrap_or("."),
                build.get("dockerfile").and_then(Value::as_str),
            )
        }
        Some(_) => {
            return Err(format!(
                "service `{service}`'s `build`, which cigen can't read"
            ));
        }
    };
    let remote = context.contains("://")
        || context.starts_with("git@")
        || context.starts_with("github.com/");
    if remote {
        return Err(format!(
            "service `{service}` builds from `{context}`, a remote context"
        ));
    }
    found.push(context.to_string());
    if let Some(dockerfile) = dockerfile {
        // A Dockerfile is relative to its context.
        found.push(match context.trim_end_matches('/') {
            "." | "" => dockerfile.to_string(),
            context => format!("{context}/{dockerfile}"),
        });
    }
    Ok(())
}

/// A service's `env_file`: one path, or a list of paths or `{ path }`.
fn env_files(env_file: Option<&Value>, found: &mut Vec<String>) {
    let paths: Vec<&Value> = match env_file {
        Some(Value::Sequence(list)) => list.iter().collect(),
        Some(one) => vec![one],
        None => Vec::new(),
    };
    for path in paths {
        let path = path
            .as_str()
            .or_else(|| path.get("path").and_then(Value::as_str));
        if let Some(path) = path {
            found.push(path.to_string());
        }
    }
}
