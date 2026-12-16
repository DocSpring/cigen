//! Where a job runs, chosen when the pipeline starts (#863): a job may have other forms, each
//! under a placement's name (a self-hosted runner, say), and the setup job picks one for each job
//! from what a command prints. A job not picked runs as written: its default form.

use super::step::Step;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::Mapping;

/// The top level's `placements:`: how the setup job chooses each job's form.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlacementsConfig {
    /// The command the setup job runs to choose: it prints a `<job>=<placement>` line for each
    /// job it places. A job it doesn't name, names wrongly, or names when the command fails runs
    /// in its default form
    pub command: String,

    /// A boolean pipeline parameter, declared by cigen, that puts every job in its default form
    /// when a pipeline is started with it `true`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_default: Option<String>,
}

/// A job's form under one placement: the keys it changes from the job as written. Each replaces
/// the job's own whole (`steps` the whole list).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlacedForm {
    /// The jobs this form needs in place of the job's own. Its hash still takes in the job's own
    /// needs too, so a change only they see reruns it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Vec<String>>,

    /// The jobs this form runs after in place of the job's own
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Vec<String>>,

    /// The steps this form runs in place of the job's own
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<Step>>,

    /// Keys passed untouched to the CircleCI job, in place of the job's own `circleci:`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        with = "Option<std::collections::BTreeMap<String, super::passed_on::PassedOnValue>>"
    )]
    pub circleci: Option<Mapping>,

    /// The mirrors this form's checkout borrows objects from (`local_clone:`), or `false`, in place
    /// of the job's own: a form on a self-hosted runner can use a folder there that the job's other
    /// forms' machines don't have
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_clone: Option<super::LocalCloneSetting>,
}
