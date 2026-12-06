//! The catalogue: the index, `src/modules/README.md`, generated from [`REGISTRY`] and checked
//! like a golden file by `tests/it/module_catalogue.rs`, and what `cigen modules` prints.
use super::{ModuleSpec, REGISTRY};
use serde::Serialize;

/// A module as `cigen modules` describes it.
#[derive(Debug, Serialize)]
pub struct ModuleInfo {
    pub name: &'static str,
    pub summary: &'static str,
    /// The toolchain family whose pins and lockfiles it adds to a job's inputs
    pub family: Option<&'static str>,
    pub providers: &'static [&'static str],
    /// Modules a job must list before this one
    pub requires: &'static [&'static str],
    pub parameters: Vec<ParameterInfo>,
    /// The module's README, with `cigen modules show`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readme: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct ParameterInfo {
    pub name: &'static str,
    pub default: &'static str,
    pub meaning: &'static str,
}

impl ModuleInfo {
    /// `spec` described, with its README when `readme` is set.
    pub fn of(spec: &ModuleSpec, readme: bool) -> Self {
        Self {
            name: spec.name,
            summary: spec.summary,
            family: (!spec.family.is_empty()).then_some(spec.family),
            providers: spec.providers,
            requires: spec.requires,
            parameters: spec
                .parameters
                .iter()
                .map(|parameter| ParameterInfo {
                    name: parameter.name,
                    default: parameter.default,
                    meaning: parameter.meaning,
                })
                .collect(),
            readme: readme.then_some(spec.readme),
        }
    }
}

/// Every registered module, in the registry's order, without their READMEs.
pub fn list() -> Vec<ModuleInfo> {
    REGISTRY
        .iter()
        .map(|spec| ModuleInfo::of(spec, false))
        .collect()
}

/// The index's Markdown.
pub fn index_markdown() -> String {
    let mut out = String::from(
        "# Modules\n\n\
         Generated from the registry in `src/modules/mod.rs`; refresh it with\n\
         `CIGEN_UPDATE_GOLDEN=1 cargo test --test it module_catalogue::`.\n\n\
         A job lists modules under `modules:`. Each module's directory holds its docs (`README.md`) and its agent skill\n\
         (`SKILL.md`).\n\n\
         | Module | Summary | Family | Providers | Parameters |\n\
         | ------ | ------- | ------ | --------- | ---------- |\n",
    );
    for spec in REGISTRY {
        let parameters: Vec<String> = spec
            .parameters
            .iter()
            .map(|parameter| format!("`{}`", parameter.name))
            .collect();
        out.push_str(&format!(
            "| [`{name}`]({name}/README.md) | {summary} | {family} | {providers} | {parameters} |\n",
            name = spec.name,
            summary = spec.summary,
            family = if spec.family.is_empty() { "none" } else { spec.family },
            providers = spec.providers.join(", "),
            parameters = parameters.join(", "),
        ));
    }
    out
}
