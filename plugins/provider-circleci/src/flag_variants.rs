//! Variant flags on CircleCI: a flag with `values`, which jobs read as
//! `<< pipeline.parameters.cigen_flag_<name> >>` (the core writes `${{ flags.<name> }}` that way).
//! Each is declared as an `enum` pipeline parameter of its two values, so CircleCI refuses any
//! other. In the setup job, `cigen flags` writes the value it picked to `values/<name>`. The hash
//! step reads it from there, and the continuation sends it as the parameter's value, so the
//! continued jobs hash and run with the value the setup job planned with. The value is one of
//! the declared words, never text from the commit; if `cigen flags` wrote nothing, it's the
//! default.

use crate::flag_steps::FLAGS_DIR;
use anyhow::{Result, bail};
use cigen::plugin::protocol::{CigenSchema, FlagVariant};
use serde_yaml::{Mapping, Value};

/// The variant behind `pipeline.parameters.cigen_flag_<name>`, if `name` is one.
pub(crate) fn for_value<'a>(schema: &'a CigenSchema, value: &str) -> Option<&'a FlagVariant> {
    let parameter = value.strip_prefix("pipeline.parameters.")?;
    schema
        .flag_variants
        .iter()
        .find(|variant| cigen::config::flag_parameter(&variant.name) == parameter)
}

/// A shell line that sets `variable` to the value `cigen flags` picked for `variant`, or its
/// default when it wrote none. The values are plain words (the core checks), so they need no
/// quoting beyond the single quotes.
pub(crate) fn read(variable: &str, variant: &FlagVariant) -> String {
    format!(
        "{variable}=$(cat \"{FLAGS_DIR}/values/{}\" 2>/dev/null) || {variable}='{}'\n",
        variant.name, variant.default_value
    )
}

/// Declares `cigen_flag_<name>` for each variant among the config's pipeline parameters, so the
/// setup config, the continued config and the continuation all carry it.
pub(crate) fn add_parameters(raw_config: &mut Value, schema: &CigenSchema) -> Result<()> {
    if schema.flag_variants.is_empty() {
        return Ok(());
    }
    let Value::Mapping(root) = raw_config else {
        bail!("the CircleCI config isn't a mapping");
    };
    let parameters = root
        .entry("parameters".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(parameters) = parameters else {
        bail!("the CircleCI `parameters:` isn't a mapping");
    };
    for variant in &schema.flag_variants {
        let name = cigen::config::flag_parameter(&variant.name);
        if parameters.contains_key(name.as_str()) {
            bail!(
                "flag `{}` has `values`, which declares the pipeline parameter `{name}`, and `parameters:` declares it too: rename yours",
                variant.name
            );
        }
        let mut definition = Mapping::new();
        definition.insert("type".into(), "enum".into());
        definition.insert(
            "enum".into(),
            Value::Sequence(variant.values.iter().map(|v| v.as_str().into()).collect()),
        );
        definition.insert("default".into(), variant.default_value.as_str().into());
        definition.insert(
            "description".into(),
            format!(
                "The `{}` flag's value, which the setup job sets from the commit",
                variant.name
            )
            .into(),
        );
        parameters.insert(name.into(), Value::Mapping(definition));
    }
    Ok(())
}
