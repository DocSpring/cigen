//! What else decides the Yarn that Corepack 0.36 runs for a Yarn 1 project pinned only in
//! `.tool-versions`. Corepack looks for the package manager from the folder Yarn runs in
//! upwards: it reads each `package.json` until one sets `packageManager`, and with none set, it
//! follows `devEngines.packageManager` in the last one it read, else the default the module
//! installs. A `.corepack.env` on the way sets Corepack's own variables (its home folder, and
//! with it the default). So in `path` and each folder above it, up to the project root:
//!
//! - a `packageManager` above `path` is refused: Corepack would run that release instead;
//! - `devEngines.packageManager` must name `yarn` at exactly the pinned release: another exact
//!   release runs instead of the pinned one, and a range resolves to the newest match from the
//!   registry. Every other shape (an array, a string, no version) is refused, as cigen can't
//!   read it exactly. Each `package.json` there is an input already (`inputs.rs`);
//! - a `.corepack.env` is refused, and so is a tracked one under `path`, which Corepack reads
//!   first when Yarn runs in a nested package.
//!
//! A nested package's `package.json` needs nothing more: Corepack reads past it to `path`'s
//! and above, so its `devEngines` never decides the release, and a `packageManager` there must
//! be an exact release (Corepack refuses a range), in a file the module hashes already.
//!
//! With `packageManager` set in `path`, Corepack runs that release, and a `devEngines` that
//! disagrees stops it (or warns, with `onFail`), so it can't change the release either.
use crate::modules::{in_path, paths};
use anyhow::{Result, bail};
use serde_json::Value;
use std::path::Path;

/// Fails unless the Yarn Corepack runs in `path` is `version`, the release `pinned_by` names.
pub fn check(root: &Path, path: &str, version: &str, pinned_by: &str) -> Result<()> {
    // Yarn run in a nested package reads the nearest `.corepack.env` first.
    let nested = crate::pathspec::list_files(root, &in_path(path, "**/.corepack.env"))?;
    if let Some(env) = nested.first() {
        bail!(
            "`{}` sets Corepack's variables for the packages under it, which can change the Yarn it runs while the job's hash stays the same; remove it, or set `\"packageManager\": \"yarn@{version}\"` in `{}`",
            env.to_string_lossy().replace('\\', "/"),
            in_path(path, "package.json")
        );
    }
    for dir in paths::dirs_up(path) {
        let env = in_path(&dir, ".corepack.env");
        if crate::tree::is_file(root, Path::new(&env))? {
            bail!(
                "`{env}` sets Corepack's variables, which can change the Yarn it runs while the job's hash stays the same; remove it, or set `\"packageManager\": \"yarn@{version}\"` in `{}`",
                in_path(path, "package.json")
            );
        }
        let file = in_path(&dir, "package.json");
        let Some(text) = crate::tree::read_to_string(root, Path::new(&file))? else {
            continue;
        };
        let json: Value = serde_json::from_str(&text)
            .map_err(|error| anyhow::anyhow!("`{file}` isn't valid JSON: {error}"))?;
        if dir != path && !json["packageManager"].is_null() {
            bail!(
                "`{file}` sets `packageManager`, which Corepack follows when it runs Yarn in `{path}`, so it would run that release rather than `yarn {version}` from `{pinned_by}`; set the same `packageManager` in `{}`",
                in_path(path, "package.json")
            );
        }
        dev_engines(
            &json["devEngines"]["packageManager"],
            &file,
            version,
            pinned_by,
        )?;
    }
    Ok(())
}

fn dev_engines(value: &Value, file: &str, version: &str, pinned_by: &str) -> Result<()> {
    let wanted = format!("`{{\"name\": \"yarn\", \"version\": \"{version}\"}}`");
    let problem = match value {
        Value::Null => return Ok(()),
        Value::Object(fields) => match (fields.get("name"), fields.get("version")) {
            (Some(Value::String(name)), Some(Value::String(given)))
                if name == "yarn" && given == version =>
            {
                return Ok(());
            }
            (Some(Value::String(name)), _) if name != "yarn" => format!("names `{name}`"),
            (None, _) => "has no `name`".to_string(),
            (Some(other), _) if !other.is_string() => format!("has the `name` `{other}`"),
            (_, Some(Value::String(given))) => format!(
                "names Yarn `{given}`, which Corepack runs instead of `{version}` from `{pinned_by}` (a range resolves to the newest matching release)"
            ),
            _ => "doesn't name Yarn at an exact release".to_string(),
        },
        Value::Array(_) => "lists several package managers".to_string(),
        other => format!("is `{other}`"),
    };
    bail!(
        "`devEngines.packageManager` in `{file}` {problem}, which cigen can't match to the Yarn `{pinned_by}` pins; make it {wanted}, or remove it"
    );
}

#[cfg(test)]
mod tests {
    use super::dev_engines;
    use serde_json::json;

    fn check(value: serde_json::Value) -> Result<(), String> {
        dev_engines(&value, "package.json", "1.22.19", ".tool-versions").map_err(|e| e.to_string())
    }

    #[test]
    fn only_yarn_at_the_pinned_release_passes() {
        assert!(check(json!(null)).is_ok());
        assert!(check(json!({"name": "yarn", "version": "1.22.19"})).is_ok());
        assert!(check(json!({"name": "yarn", "version": "1.22.19", "onFail": "warn"})).is_ok());
        for (value, problem) in [
            (
                json!({"name": "yarn", "version": "1.22.10"}),
                "names Yarn `1.22.10`",
            ),
            (
                json!({"name": "yarn", "version": "^1.22.20"}),
                "names Yarn `^1.22.20`",
            ),
            (
                json!({"name": "yarn", "version": "v1.22.19"}),
                "names Yarn `v1.22.19`",
            ),
            (
                json!({"name": "yarn"}),
                "doesn't name Yarn at an exact release",
            ),
            (json!({"name": "pnpm", "version": "9.15.0"}), "names `pnpm`"),
            (json!({"version": "1.22.19"}), "has no `name`"),
            (
                json!({"name": 1, "version": "1.22.19"}),
                "has the `name` `1`",
            ),
            (
                json!([{"name": "yarn", "version": "1.22.19"}]),
                "lists several package managers",
            ),
            (json!("yarn@1.22.19"), "is `\"yarn@1.22.19\"`"),
        ] {
            let error = check(value.clone()).unwrap_err();
            assert!(
                error.contains(&format!(
                    "`devEngines.packageManager` in `package.json` {problem}"
                )) && error.contains(r#"make it `{"name": "yarn", "version": "1.22.19"}`"#),
                "{value}: {error}"
            );
        }
    }
}
