//! The published JSON schemas, generated from the config types.
//!
//! `cigen.schema.json` describes a whole `cigen.yml`. It also fits `.cigen/config.yml` and
//! `.cigen/config/*.yml`, which hold parts of the same top level. The other files of a
//! `.cigen/` directory each hold one value from inside that document, so they get the schema
//! of that value: `workflow.schema.json` for `workflows/<name>.yml` and
//! `workflows/<name>/config.yml`, `job.schema.json` for `workflows/<name>/jobs/**/*.yml`, and
//! `command.schema.json` for `commands/<name>.yml`, and `template.schema.json` for
//! `templates/<name>.yml`. Only the top level accepts a `$schema`
//! key; point editors at the others by path, or with a
//! `# yaml-language-server: $schema=<url>` comment.
//!
//! The committed copies in `schemas/v1/` are checked by `tests/json_schema.rs`; refresh them
//! with `CIGEN_UPDATE_GOLDEN=1 cargo test --test json_schema`.

use schemars::{JsonSchema, generate::SchemaSettings};
use std::collections::BTreeMap;

use super::command::CommandDefinition;
use super::document::{ConfigDocument, WorkflowDocument};
use super::job::Job;
use super::template::JobTemplate;

/// Where the schemas are published.
pub const BASE_URL: &str = "https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1";

/// Every published schema, by file name, as pretty-printed JSON ending in a newline.
pub fn schemas() -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        (
            "cigen.schema.json",
            render::<ConfigDocument>("cigen.schema.json"),
        ),
        (
            "workflow.schema.json",
            render::<WorkflowDocument>("workflow.schema.json"),
        ),
        ("job.schema.json", render::<Job>("job.schema.json")),
        (
            "command.schema.json",
            render::<CommandDefinition>("command.schema.json"),
        ),
        (
            "template.schema.json",
            render::<JobTemplate>("template.schema.json"),
        ),
    ])
}

fn render<T: JsonSchema>(file: &str) -> String {
    let mut schema = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>();
    schema.insert("$id".into(), format!("{BASE_URL}/{file}").into());
    let mut text = serde_json::to_string_pretty(&schema).expect("a schema serializes");
    text.push('\n');
    text
}
