//! The project paths a compose file gives its services: bind-mount sources (`./db:/data`, or the
//! long form's `type: bind` with `source`), build contexts and their Dockerfiles, `env_file`s,
//! the `file` of top-level `configs` and `secrets`, and the `device` of a top-level volume the
//! local driver binds. Each as written, relative to the project directory; one from `/` or `~`
//! is outside the project. Named volumes, tmpfs and images hold nothing of the commit's, so
//! they're left out.

use super::super::mounts::{Mount, volume as short_volume};
use serde_yaml::Value;

/// Why a compose file can't be followed, for the job's note.
type Why = String;

/// Every project path `document` gives a service, or why cigen can't tell.
pub(super) fn sources(document: &Value) -> Result<Vec<String>, Why> {
    // `<<: *base` and `<<: [*a, *b]`, which compose applies and serde_yaml leaves as written.
    let mut document = document.clone();
    document
        .apply_merge()
        .map_err(|error| format!("a merge key (`<<`) cigen can't apply: {error}"))?;
    let document = &document;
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
    local_binds(document.get("volumes"), &mut found)?;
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
                // `source:target[:mode]`, split as `docker run -v` is, a Windows drive's own colon
                // (`D:\a\r\r:/w`) in its source; only a target is an anonymous volume.
                let Some(Mount::Source(source)) = short_volume(spec) else {
                    continue;
                };
                // A source that isn't a path (`data:/var/lib/db`) is a named volume.
                if source.starts_with(['.', '/', '~', '$']) || drive(&source) {
                    found.push(source);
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

/// Whether `path` starts with a Windows drive (`D:\`, `D:/`).
fn drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
        && matches!(bytes.get(2), Some(b'\\' | b'/'))
}

/// Top-level `volumes` the local driver binds to a host folder (`driver_opts: { type: none, o:
/// bind, device: ./ci }`): the device is a bind mount's source wherever a service names the
/// volume. Any other volume holds nothing of the commit's.
fn local_binds(volumes: Option<&Value>, found: &mut Vec<String>) -> Result<(), Why> {
    let Some(volumes) = volumes.and_then(Value::as_mapping) else {
        return Ok(());
    };
    for (name, volume) in volumes {
        let Some(options) = volume.get("driver_opts") else {
            continue;
        };
        // The local driver mounts `device` with `type` and `o`: `type: none` binds it, whatever
        // `o` says (`bind`, `rbind`, `ro,rbind`). Another driver reads its options itself.
        // A variable in any of them may make it a bind, or not.
        let fields = [volume.get("driver"), options.get("type"), options.get("o")];
        let variable = (fields.iter().flatten())
            .find_map(|field| field.as_str().filter(|text| text.contains('$')));
        if let Some(text) = variable {
            return Err(format!(
                "volume `{}` has `{text}`, a variable cigen can't read, in its driver or options",
                name.as_str().unwrap_or_default()
            ));
        }
        let local =
            (volume.get("driver").and_then(Value::as_str)).is_none_or(|driver| driver == "local");
        let none = options.get("type").and_then(Value::as_str) == Some("none");
        let bind = (options.get("o").and_then(Value::as_str)).is_some_and(|o| {
            o.split(',')
                .any(|option| matches!(option.trim(), "bind" | "rbind"))
        });
        if !local || !(none || bind) {
            continue;
        }
        match options.get("device").and_then(Value::as_str) {
            Some(device) => found.push(device.to_string()),
            None => {
                return Err(format!(
                    "volume `{}` binds a folder cigen can't read",
                    name.as_str().unwrap_or_default()
                ));
            }
        }
    }
    Ok(())
}
