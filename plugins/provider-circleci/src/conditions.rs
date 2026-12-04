//! Workflow run conditions, rendered as a CircleCI `when:`.
use anyhow::{Context, Result, anyhow, bail};
use cigen::plugin::protocol::{
    WorkflowCondition as ProtoWorkflowCondition,
    WorkflowConditionKind as ProtoWorkflowConditionKind,
};
use serde_yaml::{Mapping, Value};
use std::convert::TryFrom;

#[derive(Clone, Debug)]
pub(crate) struct WorkflowRunCondition {
    pub(crate) provider: Option<String>,
    pub(crate) kind: WorkflowRunConditionKind,
    pub(crate) key: Option<String>,
    pub(crate) equals_yaml: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkflowRunConditionKind {
    Parameter,
    Variable,
    Env,
    Expression,
}

impl WorkflowRunCondition {
    pub(crate) fn from_proto(proto: &ProtoWorkflowCondition) -> Result<Self> {
        let kind = ProtoWorkflowConditionKind::try_from(proto.kind)
            .map_err(|_| anyhow!("Unknown workflow condition kind value: {}", proto.kind))?;

        Ok(Self {
            provider: if proto.provider.is_empty() {
                None
            } else {
                Some(proto.provider.clone())
            },
            kind: match kind {
                ProtoWorkflowConditionKind::Parameter => WorkflowRunConditionKind::Parameter,
                ProtoWorkflowConditionKind::Variable => WorkflowRunConditionKind::Variable,
                ProtoWorkflowConditionKind::Env => WorkflowRunConditionKind::Env,
                ProtoWorkflowConditionKind::Expression => WorkflowRunConditionKind::Expression,
                ProtoWorkflowConditionKind::Unspecified => {
                    bail!("Workflow condition kind unspecified")
                }
            },
            key: if proto.key.is_empty() {
                None
            } else {
                Some(proto.key.clone())
            },
            equals_yaml: if proto.equals_yaml.is_empty() {
                None
            } else {
                Some(proto.equals_yaml.clone())
            },
        })
    }
}

pub(crate) fn build_circleci_when(conditions: &[WorkflowRunCondition]) -> Result<Option<Value>> {
    let mut clauses = Vec::new();

    for condition in conditions {
        if let Some(provider) = condition.provider.as_deref()
            && provider != "circleci"
        {
            continue;
        }

        match condition.kind {
            WorkflowRunConditionKind::Parameter => {
                let key = condition
                    .key
                    .as_deref()
                    .ok_or_else(|| anyhow!("Workflow parameter condition missing key"))?;
                let equals_value = parse_condition_equals(&condition.equals_yaml)?;
                let mut equal_values = Vec::new();
                equal_values.push(equals_value);
                equal_values.push(Value::String(format!("<< pipeline.parameters.{key} >>")));
                let mut equal_map = Mapping::new();
                equal_map.insert(Value::String("equal".into()), Value::Sequence(equal_values));
                clauses.push(Value::Mapping(equal_map));
            }
            WorkflowRunConditionKind::Variable
            | WorkflowRunConditionKind::Env
            | WorkflowRunConditionKind::Expression => {
                bail!(
                    "Workflow condition type {:?} is not supported on CircleCI",
                    condition.kind
                );
            }
        }
    }

    if clauses.is_empty() {
        return Ok(None);
    }

    if clauses.len() == 1 {
        Ok(Some(clauses.remove(0)))
    } else {
        let mut and_map = Mapping::new();
        and_map.insert(Value::String("and".into()), Value::Sequence(clauses));
        Ok(Some(Value::Mapping(and_map)))
    }
}

pub(crate) fn parse_condition_equals(equals_yaml: &Option<String>) -> Result<Value> {
    if let Some(yaml) = equals_yaml {
        let value: Value = serde_yaml::from_str(yaml)
            .with_context(|| format!("Failed to parse workflow condition value: {yaml}"))?;
        Ok(value)
    } else {
        Ok(Value::Bool(true))
    }
}
