//! The document an edit must produce: the original, parsed, with the edit applied to the value
//! at its path and nothing else. [`super::apply`] compares the placed text's document with it.

use super::Edit;
use crate::analyze::positions::Seg;
use crate::analyze::rule::EditOp;
use serde_yaml::{Mapping, Value};

/// The value at `path`, if there is one.
pub fn get<'a>(value: &'a Value, path: &[Seg]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, seg| match seg {
        Seg::Key(key) => value.as_mapping()?.get(key.as_str()),
        Seg::Index(index) => value.as_sequence()?.get(*index),
    })
}

fn get_mut<'a>(value: &'a mut Value, path: &[Seg]) -> Option<&'a mut Value> {
    path.iter().try_fold(value, |value, seg| match seg {
        Seg::Key(key) => value.as_mapping_mut()?.get_mut(key.as_str()),
        Seg::Index(index) => value.as_sequence_mut()?.get_mut(*index),
    })
}

/// `original` with `edit` applied; `pinned` is the `uses:` value a pin writes. `None` when the
/// edit doesn't fit the document (a path through a scalar, a missing sequence item).
pub fn expected(original: &Value, edit: &Edit, pinned: Option<&str>) -> Option<Value> {
    let mut doc = original.clone();
    let (last, parents) = edit.segs.split_last()?;
    match edit.op {
        EditOp::Set => {
            // Missing mappings on the way are created, as `place` writes them.
            let mut at = &mut doc;
            for seg in parents {
                at = match seg {
                    Seg::Key(key) => {
                        let mapping = at.as_mapping_mut()?;
                        if !mapping.contains_key(key.as_str()) {
                            mapping
                                .insert(Value::String(key.clone()), Value::Mapping(Mapping::new()));
                        }
                        mapping.get_mut(key.as_str())?
                    }
                    Seg::Index(index) => at.as_sequence_mut()?.get_mut(*index)?,
                };
            }
            let Seg::Key(key) = last else { return None };
            at.as_mapping_mut()?
                .insert(Value::String(key.clone()), edit.value.clone()?);
        }
        EditOp::Remove => {
            let Seg::Key(key) = last else { return None };
            let parent = get_mut(&mut doc, parents)?.as_mapping_mut()?;
            parent.remove(key.as_str())?;
            // A mapping left empty goes with its key, as `place` removes it.
            if parent.is_empty()
                && let Some((Seg::Key(parent_key), grand)) = parents.split_last()
            {
                get_mut(&mut doc, grand)?
                    .as_mapping_mut()?
                    .remove(parent_key.as_str());
            }
        }
        EditOp::Pin => {
            let at = get_mut(&mut doc, &edit.segs)?;
            at.as_str()?;
            *at = Value::String(pinned?.to_string());
        }
    }
    Some(doc)
}
