//! A workflow's part of what a provider receives (`config_to_proto`).

use super::steps::serialize_value;
use crate::plugin::protocol::{
    self, WorkflowConditionKind as ProtoWorkflowConditionKind, WorkflowDefinition,
};
use crate::schema;
use serde_yaml::Value;

pub(super) fn workflow_to_proto(
    config: &schema::CigenConfig,
    id: &str,
    workflow: &schema::WorkflowConfig,
    provider: &str,
) -> WorkflowDefinition {
    let block = workflow
        .provider_block(provider)
        .cloned()
        .unwrap_or_default();
    WorkflowDefinition {
        id: id.to_string(),
        yaml: serialize_value(&Value::Mapping(block)),
        run_when: workflow
            .run_when
            .iter()
            .map(workflow_condition_to_proto)
            .collect(),
        planner_runs_on: config.planner_runs_on(id),
        planner_sparse_checkout: config.planner_sparse_checkout(id),
        planner_gate_name: config.planner_gate_name(id).unwrap_or_default(),
        triggers_yaml: workflow
            .triggers
            .as_ref()
            .map(|triggers| {
                serialize_value(
                    &serde_yaml::to_value(triggers).expect("triggers serialize to YAML"),
                )
            })
            .unwrap_or_default(),
    }
}

fn workflow_condition_to_proto(
    condition: &schema::WorkflowCondition,
) -> protocol::WorkflowCondition {
    let kind = match condition
        .kind()
        .unwrap_or(schema::WorkflowConditionKind::Parameter)
    {
        schema::WorkflowConditionKind::Parameter => ProtoWorkflowConditionKind::Parameter as i32,
        schema::WorkflowConditionKind::Variable => ProtoWorkflowConditionKind::Variable as i32,
        schema::WorkflowConditionKind::Env => ProtoWorkflowConditionKind::Env as i32,
        schema::WorkflowConditionKind::Expression => ProtoWorkflowConditionKind::Expression as i32,
    };

    protocol::WorkflowCondition {
        kind,
        key: condition.key().unwrap_or_default().to_string(),
        equals_yaml: serialize_value(&condition.equals_value()),
        provider: condition.provider.clone().unwrap_or_default(),
        expression: condition.expression.clone().unwrap_or_default(),
    }
}
