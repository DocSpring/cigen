//! Starlark values as config values.
//!
//! A config value is a dict (string keys), list or tuple, string, int, bool or `None`. A float
//! is refused, since no config key takes one and its text could differ from what was meant; so
//! is anything else (a function, a struct), each naming the field it's at. A dict's keys stay in
//! the order they were written (serde_json's `preserve_order`), as a YAML mapping's do.

use anyhow::{Result, bail};
use serde_json::{Map, Value as Json};
use starlark::collections::SmallMap;
use starlark::values::Value;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;

/// How deeply a value may nest (dicts and lists). Well below serde_json's own limit of 128,
/// which every message to cigen has to fit under with its envelope, and far above any config.
pub const MAX_DEPTH: usize = 64;

/// A registration's keyword arguments as a mapping, `path` being the key it's for.
pub fn fields(fields: SmallMap<String, Value<'_>>, path: &[String]) -> Result<Json> {
    let mut map = Map::new();
    for (key, value) in fields {
        let at = format!("{}.{key}", path.join("."));
        let value = to_json(value, &at, 0)?;
        map.insert(key, value);
    }
    Ok(Json::Object(map))
}

/// `value` as JSON. `depth` counts the dicts and lists around it.
fn to_json(value: Value<'_>, at: &str, depth: usize) -> Result<Json> {
    let kind = value.get_type();
    if matches!(kind, "list" | "tuple" | "dict") && depth >= MAX_DEPTH {
        bail!(
            "`{at}` nests dicts and lists more than {MAX_DEPTH} deep, which no config needs: look \
             for a value that contains itself or a recursion that builds one"
        );
    }
    Ok(match kind {
        "NoneType" => Json::Null,
        "bool" => Json::Bool(value.unpack_bool().unwrap_or_default()),
        "int" => {
            let number = value.to_json_value()?;
            if number.as_i64().is_none() {
                bail!("`{at}` is {value}, outside the 64-bit range config ints take");
            }
            number
        }
        "string" => Json::String(value.unpack_str().unwrap_or_default().to_string()),
        "list" | "tuple" => {
            let items = match ListRef::from_value(value) {
                Some(list) => list.content(),
                None => TupleRef::from_value(value).map_or(&[][..], |tuple| tuple.content()),
            };
            let mut sequence = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                sequence.push(to_json(*item, &format!("{at}[{index}]"), depth + 1)?);
            }
            Json::Array(sequence)
        }
        "dict" => {
            let Some(dict) = DictRef::from_value(value) else {
                bail!("`{at}` is a dict cigen can't read");
            };
            let mut map = Map::new();
            for (key, item) in dict.iter() {
                let Some(name) = key.unpack_str() else {
                    bail!(
                        "`{at}` has the key {key} ({}): config keys are strings",
                        key.get_type()
                    );
                };
                map.insert(
                    name.to_string(),
                    to_json(item, &format!("{at}.{name}"), depth + 1)?,
                );
            }
            Json::Object(map)
        }
        "float" => {
            bail!("`{at}` is the float {value}: config takes no floats; write a string or an int")
        }
        other => bail!(
            "`{at}` is a {other}, which isn't config: use dicts, lists, strings, ints, bools \
             and None"
        ),
    })
}
