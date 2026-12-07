//! Commands as a provider receives them.

use super::steps::{mapping_to_string_map, serialize_value, step_to_proto};
use crate::plugin::protocol::{
    CommandDefinition as ProtoCommandDefinition, CommandParameter as ProtoCommandParameter,
};
use crate::schema;

pub(super) fn command_to_proto(command: &schema::CommandDefinition) -> ProtoCommandDefinition {
    ProtoCommandDefinition {
        description: command.description.clone().unwrap_or_default(),
        parameters: command
            .parameters
            .iter()
            .map(|(name, parameter)| (name.clone(), command_parameter_to_proto(parameter)))
            .collect(),
        steps: command.steps.iter().map(step_to_proto).collect(),
        extra: command
            .extra
            .iter()
            .map(|(k, v)| (k.clone(), serialize_value(v)))
            .collect(),
    }
}

fn command_parameter_to_proto(parameter: &schema::CommandParameter) -> ProtoCommandParameter {
    ProtoCommandParameter {
        r#type: parameter.parameter_type.clone().unwrap_or_default(),
        description: parameter.description.clone().unwrap_or_default(),
        default_yaml: parameter
            .default
            .as_ref()
            .map(serialize_value)
            .unwrap_or_default(),
        extra: mapping_to_string_map(&parameter.extra),
    }
}
