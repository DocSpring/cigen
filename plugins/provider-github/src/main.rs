/// GitHub Actions Provider Plugin for CIGen
use anyhow::Result;
use cigen::plugin::protocol::*;

mod artifacts;
mod context;
mod hash_step;
mod install;
mod job;
mod job_ids;
mod left_out;
mod logins;
mod params;
mod pin_comments;
mod planner;
mod producers;
mod runner;
mod runs_on;
mod scripts;
mod services;
mod setup;
mod shared_files;
mod skip;
mod stand_in;
mod state_paths;
mod step_scripts;
mod steps;
mod user_steps;
mod workflow;
mod working_directory;
mod yaml;

use workflow::build_workflow_fragments;
use yaml::make_diagnostic;

/// Plugin version and metadata
const PLUGIN_NAME: &str = "provider/github";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const PROTOCOL_VERSION: u32 = 1;

fn main() -> Result<()> {
    // Initialize logging to stderr (stdout is used for protobuf messages)
    // Note: Use underscores in environment variable (e.g., RUST_LOG=cigen_provider_github=debug)
    // even though the plugin name uses slashes (provider/github)
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("cigen_provider_github=info".parse()?),
        )
        .with_target(false)
        .without_time()
        .init();

    tracing::info!("Starting {} v{}", PLUGIN_NAME, PLUGIN_VERSION);

    // Use simple stdio communication with length-prefixed framing
    // Phase 1: Just handle handshake, exit after
    // Phase 2: Message loop for multiple requests

    use cigen::plugin::framing::{receive_message, send_message};
    use std::io::{stdin, stdout};

    // Read Hello message from stdin
    let hello: Hello = receive_message(&mut stdin().lock())?;

    tracing::info!(
        "Received handshake from core version {} (protocol {})",
        hello.core_version,
        hello.core_protocol
    );

    // Verify protocol compatibility
    if hello.core_protocol != PROTOCOL_VERSION {
        anyhow::bail!(
            "Protocol version mismatch: core={}, plugin={}",
            hello.core_protocol,
            PROTOCOL_VERSION
        );
    }

    // Send PluginInfo response
    let info = PluginInfo {
        name: PLUGIN_NAME.to_string(),
        version: PLUGIN_VERSION.to_string(),
        protocol: PROTOCOL_VERSION,
        capabilities: vec![
            "provider:github".to_string(),
            "cache:native".to_string(),
            "matrix:build".to_string(),
        ],
        requires: vec![],
        conflicts_with: vec!["provider:*".to_string()],
        metadata: Default::default(),
    };

    send_message(&info, &mut stdout().lock())?;

    tracing::info!("Handshake successful, plugin info sent");

    // Message loop: handle Plan and Generate requests
    tracing::info!("Entering message loop...");

    let mut stdin = stdin().lock();
    let mut stdout = stdout().lock();

    loop {
        match receive_message::<PlanRequest, _>(&mut stdin) {
            Ok(_plan_req) => {
                tracing::info!("Received PlanRequest");

                let plan_result = PlanResult {
                    resources: vec![],
                    deps: vec![],
                    diagnostics: vec![],
                };

                send_message(&plan_result, &mut stdout)?;
                tracing::info!("Sent PlanResult");
            }
            Err(_) => {
                // Parent closed the pipe - normal termination
                break;
            }
        }

        match receive_message::<GenerateRequest, _>(&mut stdin) {
            Ok(gen_req) => {
                tracing::info!("Received GenerateRequest for target: {}", gen_req.target);

                let gen_result = build_generate_result(&gen_req, &hello.core_version);

                tracing::info!(
                    "Sending GenerateResult with {} fragment(s)",
                    gen_result.fragments.len()
                );
                send_message(&gen_result, &mut stdout)?;
            }
            Err(_) => {
                // Parent closed the pipe - normal termination
                break;
            }
        }
    }

    tracing::debug!("Plugin loop terminated");
    Ok(())
}

/// `core_version` is the version of the cigen that sent the request, from the handshake.
fn build_generate_result(req: &GenerateRequest, core_version: &str) -> GenerateResult {
    let schema = match &req.schema {
        Some(schema) => schema,
        None => {
            return GenerateResult {
                fragments: vec![],
                diagnostics: vec![make_diagnostic(
                    "unknown",
                    anyhow::anyhow!("GenerateRequest missing schema"),
                )],
            };
        }
    };
    let (fragments, diagnostics) = build_workflow_fragments(schema, core_version);
    GenerateResult {
        fragments,
        diagnostics,
    }
}
