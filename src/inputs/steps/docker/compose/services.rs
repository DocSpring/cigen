//! The project paths a compose file gives its services: bind-mount sources (`./db:/data`, or the
//! long form's `type: bind` with `source`), build contexts and their Dockerfiles, `env_file`s,
//! the `file` of top-level `configs` and `secrets`, and the `device` of a top-level volume the
//! local driver binds. Each as written, relative to the project directory; one from `/` or `~`
//! is outside the project. Named volumes and tmpfs hold nothing of the commit's, so they're left
//! out. The images a service pulls or builds on are read by [`images`] (#808).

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

/// An image a compose file's service runs from.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Image {
    /// `image:`, which compose pulls when it doesn't have it.
    Pulled(String),
    /// `build:`'s Dockerfile (relative to the project), with the build's `args`.
    Built {
        dockerfile: String,
        args: crate::inputs::steps::docker::dockerfile::BuildArgs,
    },
}

/// The images the services of `documents` (a compose command's files, in the order compose
/// merges them) run from. Compose pulls a service's `image:` unless its `pull_policy` (the last
/// file's that sets one) is `build` or `never`, even beside a `build:` (it builds only when the
/// pull fails), and a build pulls its Dockerfile's `FROM`. An `image:` or `build:` a later file
/// replaces is read too: reading more can only rerun the job.
pub(super) fn images(documents: &[Value]) -> Result<Vec<Image>, Why> {
    let mut pulled: Vec<(String, String)> = Vec::new();
    let mut policies: std::collections::BTreeMap<String, String> = Default::default();
    let mut found = Vec::new();
    for document in documents {
        let mut document = document.clone();
        document
            .apply_merge()
            .map_err(|error| format!("a merge key (`<<`) cigen can't apply: {error}"))?;
        let Some(services) = document.get("services").and_then(Value::as_mapping) else {
            continue;
        };
        for (name, service) in services {
            let name = name.as_str().unwrap_or_default();
            if let Some(policy) = service.get("pull_policy") {
                let Some(policy) = policy.as_str() else {
                    return Err(format!(
                        "service `{name}`'s `pull_policy`, which isn't text"
                    ));
                };
                policies.insert(name.to_string(), policy.to_string());
            }
            if let Some(image) = service.get("image") {
                let Some(image) = image.as_str() else {
                    return Err(format!("service `{name}`'s `image`, which isn't text"));
                };
                pulled.push((name.to_string(), image.trim().to_string()));
            }
            found.extend(built(name, service)?);
        }
    }
    for (name, image) in pulled {
        if !matches!(
            policies.get(&name).map(String::as_str),
            Some("build" | "never")
        ) {
            found.push(Image::Pulled(image));
        }
    }
    Ok(found)
}

/// The build of `service`, if it has one: its Dockerfile and what it passes it.
fn built(name: &str, service: &Value) -> Result<Option<Image>, Why> {
    let (context, dockerfile, args) = match service.get("build") {
        None => return Ok(None),
        Some(Value::String(context)) => (context.as_str(), None, None),
        Some(build) => (
            build.get("context").and_then(Value::as_str).unwrap_or("."),
            build.get("dockerfile").and_then(Value::as_str),
            build.get("args"),
        ),
    };
    if build_inline(service) {
        return Err(format!(
            "service `{name}`'s `dockerfile_inline`, a Dockerfile whose `FROM` cigen doesn't read"
        ));
    }
    let context = context.trim_end_matches('/');
    let dockerfile = dockerfile.unwrap_or("Dockerfile");
    let dockerfile = match context {
        "." | "" => dockerfile.to_string(),
        context => format!("{context}/{dockerfile}"),
    };
    let mut inputs = build_args(name, args)?;
    let unreadable = || format!("service `{name}`'s `additional_contexts`, which cigen can't read");
    match service
        .get("build")
        .and_then(|build| build.get("additional_contexts"))
    {
        None => {}
        Some(Value::Mapping(contexts)) => {
            for (key, value) in contexts {
                let (Some(key), Some(value)) = (key.as_str(), value.as_str()) else {
                    return Err(unreadable());
                };
                inputs.contexts.insert(key.to_string(), value.to_string());
            }
        }
        Some(Value::Sequence(contexts)) => {
            for context in contexts {
                inputs.add_context(context.as_str().ok_or_else(unreadable)?);
            }
        }
        Some(_) => return Err(unreadable()),
    }
    Ok(Some(Image::Built {
        dockerfile,
        args: inputs,
    }))
}

fn build_inline(service: &Value) -> bool {
    (service.get("build")).is_some_and(|build| build.get("dockerfile_inline").is_some())
}

/// A build's `args`: a mapping, or a list of `NAME=value` (a bare `NAME` takes the environment's).
fn build_args(
    service: &str,
    args: Option<&Value>,
) -> Result<crate::inputs::steps::docker::dockerfile::BuildArgs, Why> {
    let mut found = crate::inputs::steps::docker::dockerfile::BuildArgs::default();
    match args {
        None => {}
        Some(Value::Mapping(args)) => {
            for (name, value) in args {
                let name = name.as_str().unwrap_or_default().to_string();
                let value = match value {
                    Value::Null => None,
                    Value::String(text) => Some(text.clone()),
                    Value::Number(number) => Some(number.to_string()),
                    Value::Bool(flag) => Some(flag.to_string()),
                    _ => {
                        return Err(format!(
                            "service `{service}`'s build arg `{name}`, which cigen can't read"
                        ));
                    }
                };
                found.args.insert(name, value);
            }
        }
        Some(Value::Sequence(args)) => {
            for arg in args {
                let Some(arg) = arg.as_str() else {
                    return Err(format!(
                        "service `{service}`'s build `args`, which cigen can't read"
                    ));
                };
                found.add_arg(arg);
            }
        }
        Some(_) => {
            return Err(format!(
                "service `{service}`'s build `args`, which cigen can't read"
            ));
        }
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
            // `additional_contexts` are read with the build's Dockerfile (`images`): an image is
            // looked up, and any other kind makes the job always run.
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
