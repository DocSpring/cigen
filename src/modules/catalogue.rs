//! The catalogue index, `src/modules/README.md`, generated from [`REGISTRY`] and checked like a
//! golden file by `tests/module_catalogue.rs`.
use super::REGISTRY;

/// The index's Markdown.
pub fn index_markdown() -> String {
    let mut out = String::from(
        "# Modules\n\n\
         Generated from the registry in `src/modules/mod.rs`; refresh it with\n\
         `CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`.\n\n\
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
