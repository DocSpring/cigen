//! CircleCI provider plugin for cigen: a setup config that skips jobs whose inputs already passed,
//! continued with the main config.
#![allow(clippy::needless_borrows_for_generic_args)]

use anyhow::{Context, Result, anyhow};
use cigen::plugin::protocol::{
    GenerateRequest, GenerateResult, Hello, PlanRequest, PlanResult, PluginInfo,
};
use std::collections::BTreeMap;

mod baseline_steps;
mod commands;
mod conditions;
mod context;
mod continuation;
mod flag_gates;
mod flag_steps;
mod gate;
mod heredoc;
mod install;
mod job;
mod job_keys;
mod left_out;
mod local_clone;
mod main_config;
mod options;
mod outputs;
mod outputs_warnings;
mod passes;
mod pipeline_contexts;
mod pipeline_values;
mod placements;
mod plan_graph;
mod recorder;
mod setup_config;
mod setup_job;
mod sparse;
mod ssh;
mod stand_in;
mod steps;
mod store;
mod tag_pipelines;
mod tags;
mod toolchains;
mod triggers;
mod yaml;

use context::build_circleci_fragments;
use yaml::make_diagnostic;

const PLUGIN_NAME: &str = "provider/circleci";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const PROTOCOL_VERSION: u32 = 1;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("cigen_provider_circleci=info".parse()?),
        )
        .with_target(false)
        .without_time()
        .init();

    tracing::info!("Starting {PLUGIN_NAME} v{PLUGIN_VERSION}");

    use cigen::plugin::framing::{receive_message, send_message};
    use std::io::{stdin, stdout};

    let mut stdin = stdin().lock();
    let mut stdout = stdout().lock();

    let hello: Hello = receive_message(&mut stdin).context("Failed to read Hello message")?;
    if hello.core_protocol != PROTOCOL_VERSION {
        anyhow::bail!(
            "Protocol version mismatch: core={}, plugin={PROTOCOL_VERSION}",
            hello.core_protocol
        );
    }

    let info = PluginInfo {
        name: PLUGIN_NAME.to_string(),
        version: PLUGIN_VERSION.to_string(),
        protocol: PROTOCOL_VERSION,
        capabilities: vec!["provider:circleci".to_string()],
        requires: vec![],
        conflicts_with: vec!["provider:*".to_string()],
        metadata: BTreeMap::new(),
    };

    send_message(&info, &mut stdout).context("Failed to send PluginInfo")?;
    tracing::info!("Handshake complete, entering message loop");

    loop {
        match receive_message::<PlanRequest, _>(&mut stdin) {
            Ok(_plan_request) => {
                let plan_result = PlanResult {
                    resources: vec![],
                    deps: vec![],
                    diagnostics: vec![],
                };
                send_message(&plan_result, &mut stdout).context("Failed to send PlanResult")?;
            }
            Err(_) => {
                // Parent closed the pipe - normal termination
                break;
            }
        }

        match receive_message::<GenerateRequest, _>(&mut stdin) {
            Ok(generate_request) => {
                tracing::info!(
                    "Received GenerateRequest for target: {}",
                    generate_request.target
                );

                let result = match generate_request.schema.as_ref() {
                    Some(schema) => match build_circleci_fragments(schema, &hello.core_version) {
                        Ok((fragments, diagnostics)) => GenerateResult {
                            fragments,
                            diagnostics,
                        },
                        Err(error) => GenerateResult {
                            fragments: vec![],
                            diagnostics: vec![make_diagnostic("CIRCLECI_GENERATE_ERROR", error)],
                        },
                    },
                    None => GenerateResult {
                        fragments: vec![],
                        diagnostics: vec![make_diagnostic(
                            "CIRCLECI_GENERATE_ERROR",
                            anyhow!("GenerateRequest missing schema"),
                        )],
                    },
                };

                send_message(&result, &mut stdout).context("Failed to send GenerateResult")?;
            }
            Err(_) => {
                // Parent closed the pipe - normal termination
                break;
            }
        }
    }

    Ok(())
}
