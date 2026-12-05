//! `cigen modules list` and `cigen modules show <name>`: the modules a job can list under
//! `modules:`, with their parameters, read from the registry the docs are generated from.

use super::report::{OutputFormat, print_json};
use anyhow::Result;
use cigen::modules::catalogue::{ModuleInfo, list};
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum ModulesCommand {
    /// List every module: its summary, toolchain family, providers and parameters
    List {
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Show one module: its parameters with their defaults and meanings, then its README
    Show {
        /// The module's name, as a job lists it under `modules:`
        name: String,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
}

impl ModulesCommand {
    pub fn format(&self) -> OutputFormat {
        match self {
            ModulesCommand::List { format } | ModulesCommand::Show { format, .. } => *format,
        }
    }
}

pub fn modules_command(command: ModulesCommand) -> Result<()> {
    match command {
        ModulesCommand::List { format } => {
            let modules = list();
            match format {
                OutputFormat::Json => print_json(&serde_json::json!({ "modules": modules })),
                OutputFormat::Text => {
                    print!("{}", render_list(&modules));
                    Ok(())
                }
            }
        }
        ModulesCommand::Show { name, format } => {
            let spec = match cigen::modules::find(&name) {
                Ok(spec) => spec,
                // As JSON, the problem keeps its code and suggestion; as text, it reads as before.
                Err(problem) if format == OutputFormat::Json => {
                    let mut error = cigen::config::ConfigError::new(problem.code, problem.message);
                    error.suggestion = problem.suggestion;
                    return Err(error.into());
                }
                Err(problem) => anyhow::bail!("{problem}"),
            };
            let module = ModuleInfo::of(spec, true);
            match format {
                OutputFormat::Json => print_json(&module),
                OutputFormat::Text => {
                    print!("{}", render_show(&module));
                    Ok(())
                }
            }
        }
    }
}

fn render_list(modules: &[ModuleInfo]) -> String {
    let mut out = String::new();
    for module in modules {
        let names: Vec<&str> = module.parameters.iter().map(|p| p.name).collect();
        out.push_str(&format!(
            "{}: {}\n  {}\n  parameters: {}\n",
            module.name,
            module.summary,
            facts(module),
            names.join(", ")
        ));
    }
    out.push_str("\n`cigen modules show <name>` shows a module's parameters and docs.\n");
    out
}

/// Its family, providers and the modules it needs, on one line.
fn facts(module: &ModuleInfo) -> String {
    let mut facts = vec![
        format!("family: {}", module.family.unwrap_or("none")),
        format!("providers: {}", module.providers.join(", ")),
    ];
    if !module.requires.is_empty() {
        facts.push(format!("needs first: {}", module.requires.join(", ")));
    }
    facts.join("; ")
}

fn render_show(module: &ModuleInfo) -> String {
    let mut out = format!(
        "Module `{}`: {}\n  {}\n\nParameters:\n",
        module.name,
        module.summary,
        facts(module)
    );
    for parameter in &module.parameters {
        out.push_str(&format!(
            "  {} (default: {})\n    {}\n",
            parameter.name, parameter.default, parameter.meaning
        ));
    }
    out.push_str(
        "\nThe inputs it adds depend on its parameters and the project: `cigen explain <job>` shows a job's.\n",
    );
    if let Some(readme) = module.readme {
        out.push('\n');
        out.push_str(readme);
    }
    out
}
