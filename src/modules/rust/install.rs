//! The `rust` module's install step, in POSIX sh. rustup can fail to install a toolchain that
//! the runner image already holds partly ("detected conflict: 'bin/cargo-clippy'"), or succeed
//! with a tool missing ("'cargo' is not installed for the toolchain"). So after installing, the
//! step runs `rustc`, `cargo` and the tools of the components the job asked for; if the install
//! or that check fails, it uninstalls the toolchain (or removes its directory), installs it once
//! more, and fails with a clear error if it still doesn't work.

use super::{Rust, Toolchain};
use crate::schema::{RunCommand, RunStep, Step};
use std::collections::BTreeMap;

/// The command a component puts on the toolchain, run with `--version` to check it installed.
/// A component with none (`rust-src`, `llvm-tools`) isn't checked. Miri's goes through cargo:
/// `cargo-miri` run by itself exits 1 ("called without RUSTC set"), and `cargo miri --version`
/// prints the version without setting Miri's sysroot up.
const TOOLS: &[(&str, &str)] = &[
    ("clippy", "cargo-clippy"),
    ("rustfmt", "rustfmt"),
    ("rust-analyzer", "rust-analyzer"),
    ("miri", "cargo miri"),
];

/// The toolchain a toolchain file names, as rustup reports it (`stable-x86_64-unknown-linux-gnu`).
const ACTIVE: &str = "\"$(rustup show active-toolchain | cut -d' ' -f1)\"";

impl Rust {
    pub(super) fn install_step(&self, provider: &str) -> Step {
        let mut command = self.install_command();
        // The job's channel over the toolchain file, for the job's later steps too: rustup reads
        // `RUSTUP_TOOLCHAIN` before any file.
        if let (Some(_), Some(channel)) = (&self.overrides, self.channel()) {
            command.push_str(&match provider {
                "circleci" => {
                    format!("echo 'export RUSTUP_TOOLCHAIN={channel}' >> \"$BASH_ENV\"\n")
                }
                _ => format!("echo \"RUSTUP_TOOLCHAIN={channel}\" >> \"$GITHUB_ENV\"\n"),
            });
        }
        Step::Run(RunStep {
            run: RunCommand::Command(command),
            name: Some("Install Rust toolchain".to_string()),
            env: self.msrv_env(),
            condition: None,
            trust_inputs: None,
            extra: BTreeMap::new(),
        })
    }

    fn install_command(&self) -> String {
        let mut lines = Vec::new();
        if self.path != "." {
            lines.push(format!("cd {}", self.path));
        }
        let (install, toolchain, name) = match &self.toolchain {
            Toolchain::File(_) => {
                let mut install = vec![
                    "rustup toolchain install".to_string(),
                    // `install` keeps a channel the runner image already has, however old, so
                    // the job would build with an older release than the one its hash resolved.
                    format!("rustup update --no-self-update {ACTIVE}"),
                ];
                if !self.components.is_empty() {
                    install.push(format!(
                        "rustup component add {}",
                        self.components.join(" ")
                    ));
                }
                if !self.targets.is_empty() {
                    install.push(format!("rustup target add {}", self.targets.join(" ")));
                }
                (
                    install,
                    ACTIVE.to_string(),
                    "the toolchain file's Rust".to_string(),
                )
            }
            Toolchain::Channel(_) | Toolchain::Msrv(_) => {
                let channel = self.channel().unwrap_or_default();
                let mut install = format!("rustup toolchain install {channel} --profile minimal");
                if !self.components.is_empty() {
                    install.push_str(&format!(" --component {}", self.components.join(",")));
                }
                if !self.targets.is_empty() {
                    install.push_str(&format!(" --target {}", self.targets.join(",")));
                }
                (vec![install], channel.clone(), format!("Rust {channel}"))
            }
        };
        let mut checks = vec![
            format!("rustup run {toolchain} rustc --version"),
            format!("rustup run {toolchain} cargo --version"),
        ];
        for component in &self.components {
            if let Some((_, tool)) = TOOLS.iter().find(|(name, _)| name == component) {
                checks.push(format!("rustup run {toolchain} {tool} --version"));
            }
        }
        lines.push(format!(
            "cigen_rust_install() {{\n  {}\n}}",
            install.join(" &&\n  ")
        ));
        lines.push(format!(
            "cigen_rust_works() {{\n  {}\n}}",
            checks.join(" &&\n  ")
        ));
        lines.push(format!(
            concat!(
                "if ! {{ cigen_rust_install && cigen_rust_works; }}; then\n",
                "  echo \"warning: {name} didn't install whole; uninstalling it and installing it again\" >&2\n",
                "  cigen_rust_toolchain={toolchain}\n",
                // Never an empty name, `.`, `..` or a path: the directory removed would be every
                // toolchain's, or rustup's whole home. The module refuses such a channel too.
                "  if [ -n \"$cigen_rust_toolchain\" ]; then\n",
                "    rustup toolchain uninstall \"$cigen_rust_toolchain\" ||\n",
                "      case \"$cigen_rust_toolchain\" in\n",
                "        .*|*/*) ;;\n",
                "        *) rm -rf \"${{RUSTUP_HOME:-$HOME/.rustup}}/toolchains/$cigen_rust_toolchain\" \
                 \"${{RUSTUP_HOME:-$HOME/.rustup}}/toolchains/$cigen_rust_toolchain-\"* ;;\n",
                "      esac\n",
                "  fi\n",
                "  if ! {{ cigen_rust_install && cigen_rust_works; }}; then\n",
                "    echo \"error: {name} still isn't installed whole after a second attempt: rustc, cargo and the tools of the components the job asked for must run\" >&2\n",
                "    exit 1\n",
                "  fi\n",
                "fi"
            ),
            name = name,
            toolchain = toolchain,
        ));
        if let Some(channel) = self.channel() {
            lines.push(format!("rustup default {channel}"));
        }
        lines.join("\n") + "\n"
    }
}

#[cfg(all(test, unix))]
mod tests;
