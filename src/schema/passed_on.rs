//! The entries of the maps cigen passes on as written (`github:`, `circleci:`, `checkout:`):
//! any value but null. The loader refuses an empty entry (`config/templates/empty.rs`), so the
//! schema does too.

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use std::borrow::Cow;

/// A passed-on entry as the schema allows it: anything but null.
pub struct PassedOnValue;

impl JsonSchema for PassedOnValue {
    fn schema_name() -> Cow<'static, str> {
        "PassedOnValue".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Passed on as written: any value but empty (null)",
            "not": { "type": "null" }
        })
    }
}
