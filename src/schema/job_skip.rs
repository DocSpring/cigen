//! A job's `skip:` as the schema allows it: a [`SkipMode`](super::workflow::SkipMode), or `false`
//! for a job without `inputs` that runs every time on purpose. Loading takes `false` out before
//! it reads the job (`config::skip_false`), so the job's `skip` stays a mode.

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use std::borrow::Cow;

pub struct JobSkip;

impl JsonSchema for JobSkip {
    fn schema_name() -> Cow<'static, str> {
        "JobSkip".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let mode = generator.subschema_for::<super::workflow::SkipMode>();
        json_schema!({
            "anyOf": [
                mode,
                {
                    "description": "`false`: the job has no `inputs` and runs on every commit on purpose",
                    "const": false
                }
            ]
        })
    }
}
