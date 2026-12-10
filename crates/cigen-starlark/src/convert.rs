//! Starlark values as config values.
//!
//! A config value is a dict (string keys), list or tuple, string, int, bool or `None`. A float
//! is refused, since no config key takes one and its text could differ from what was meant; so
//! is anything else (a function, a struct), each naming the field it's at.

use anyhow::{Result, bail};
use serde_json::{Map, Value as Json};
use starlark::collections::SmallMap;
use starlark::values::Value;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;

/// A registration's keyword arguments as a mapping, `path` being the key it's for.
pub fn fields(fields: SmallMap<String, Value<'_>>, path: &[String]) -> Result<Json> {
    let mut map = Map::new();
    for (key, value) in fields {
        let at = format!("{}.{key}", path.join("."));
        let value = to_json(value, &at)?;
        map.insert(key, value);
    }
    Ok(Json::Object(map))
}

fn to_json(value: Value<'_>, at: &str) -> Result<Json> {
    Ok(match value.get_type() {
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
                sequence.push(to_json(*item, &format!("{at}[{index}]"))?);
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
                map.insert(name.to_string(), to_json(item, &format!("{at}.{name}"))?);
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
