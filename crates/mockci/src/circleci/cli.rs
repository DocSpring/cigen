//! The `circleci` and `circleci-agent` commands a CircleCI job has on its `PATH`. mockci models
//! `circleci step halt` and `circleci-agent step halt`, the same halt under its two names, and `circleci run oidc get --v3`, which prints a V3 OIDC token for the job's own claims
//! (`CircleciOidcClaims`), with the audience `--claims '{"aud": …}'` or `--aud` asks for, the
//! organization's id otherwise. Only `aud` can be chosen. A job with no grant (no OIDC provider,
//! or a fork build) gets no token: the command fails.

use super::env::branch;
use crate::event::Event;
use crate::oidc::{CircleciOidcClaims, OidcGrant};
use crate::sim::Simulator;
use std::path::Path;

const SCRIPT: &str = r#"#!/bin/sh
if [ "$1 $2" = "step halt" ] && [ $# -eq 2 ]; then
  : > '@HALT@'
  exit 0
fi
if [ "$1 $2 $3" = "run oidc get" ]; then
  shift 3
  version=
  aud=
  chosen=
  while [ $# -gt 0 ]; do
    case "$1" in
      --v1|--v2|--v3)
        [ -z "$version" ] || { echo "circleci run oidc get: pass only one of --v1, --v2 and --v3" >&2; exit 1; }
        version=$1 ;;
      --aud|--claims)
        [ $# -ge 2 ] || { echo "circleci run oidc get: $1 needs a value" >&2; exit 1; }
        [ -z "$chosen" ] || { echo "circleci run oidc get: --aud and --claims can't be combined" >&2; exit 1; }
        chosen=$1
        if [ "$1" = --aud ]; then
          aud=$2
        else
          aud=$(printf '%s' "$2" | sed -n 's/^ *{ *"aud" *: *"\([^"]*\)" *} *$/\1/p')
          [ -n "$aud" ] || { echo "circleci run oidc get: only the aud claim is customizable" >&2; exit 1; }
        fi
        shift ;;
      --root-issuer) echo "mockci models only the organization's issuer, not --root-issuer" >&2; exit 1 ;;
      *) echo "circleci run oidc get: unknown flag $1" >&2; exit 1 ;;
    esac
    shift
  done
  [ "$version" = --v3 ] || { echo "mockci models only V3 tokens: pass --v3" >&2; exit 1; }
  case "$aud" in
    "") aud='@ORG@' ;;
    *[!A-Za-z0-9._:-]*) echo "mockci models only audiences of letters, digits and . _ : -" >&2; exit 1 ;;
  esac
  url='@URL@'
  if [ -z "$url" ]; then
    echo "circleci run oidc get: no OIDC token for this job" >&2
    exit 1
  fi
  response=$(curl -fsS -H 'Authorization: bearer @TOKEN@' "$url&audience=$aud") || exit 1
  token=$(printf '%s' "$response" | sed -n 's/^.*"value" *: *"\([^"]*\)".*$/\1/p')
  [ -n "$token" ] || { echo "circleci run oidc get: no token in the answer" >&2; exit 1; }
  printf '%s\n' "$token"
  exit 0
fi
echo "mockci models only 'circleci step halt' and 'circleci run oidc get', not 'circleci $*'" >&2
exit 1
"#;

/// `circleci-agent`: only `step halt`, which halts the job as `circleci step halt` does.
const AGENT_SCRIPT: &str = r#"#!/bin/sh
if [ "$1 $2" = "step halt" ] && [ $# -eq 2 ]; then
  : > '@HALT@'
  exit 0
fi
echo "mockci models only 'circleci-agent step halt', not 'circleci-agent $*'" >&2
exit 1
"#;

/// Writes the job's `circleci-agent` command to `path`: its halt writes `halt`.
pub fn write_agent(path: &Path, halt: &Path) -> anyhow::Result<()> {
    let halt = halt.to_string_lossy();
    anyhow::ensure!(
        !halt.contains('\''),
        "mockci can't put `{halt}` in the circleci-agent command"
    );
    crate::write_executable(path, &AGENT_SCRIPT.replace("@HALT@", &halt))
}

/// Writes the job's `circleci` command to `path`, with the job's grant, if it has one.
pub fn write(
    path: &Path,
    halt: &Path,
    org_id: &str,
    grant: Option<&OidcGrant>,
) -> anyhow::Result<()> {
    let (url, token) = grant.map_or(("", ""), |grant| {
        (grant.request_url.as_str(), grant.request_token.as_str())
    });
    // Each value goes between single quotes: none may hold one.
    for value in [&halt.to_string_lossy(), org_id, url, token] {
        anyhow::ensure!(
            !value.contains('\''),
            "mockci can't put `{value}` in the circleci command"
        );
    }
    let script = SCRIPT
        .replace("@HALT@", &halt.to_string_lossy())
        .replace("@ORG@", org_id)
        .replace("@URL@", url)
        .replace("@TOKEN@", token);
    crate::write_executable(path, &script)
}

/// The V3 claims of a job of the pipeline `event` started: the checkout and the config both come
/// from the branch it builds.
pub fn claims(
    sim: &Simulator,
    event: &Event,
    repo_name: &str,
    (job, job_row): (&str, i64),
) -> CircleciOidcClaims {
    let git_ref = format!("refs/heads/{}", branch(event));
    let source = format!("github.com/mockci/{repo_name}");
    CircleciOidcClaims {
        org_id: sim.circleci_ids.0.clone(),
        project_id: sim.circleci_ids.1.clone(),
        user_id: "00000000-0000-4000-8000-0000000000c5".into(),
        checkout_source: source.clone(),
        checkout_ref: git_ref.clone(),
        config_source: source,
        config_ref: git_ref,
        job_id: format!("mockci-job-{job_row}"),
        ssh_rerun: sim.ssh_rerun_claim(job),
    }
}
