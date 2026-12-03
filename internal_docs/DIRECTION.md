# Direction

Decided December 2026. This is where cigen is going. What exists today is in [STATUS.md](STATUS.md); when the two
disagree, STATUS.md describes the code and this file describes the goal.

## What cigen is

An agent-first CI compiler whose main job is **skipping work that already passed, and getting that right**.

- You write one small config in `.cigen/`.
- `cigen generate` writes native provider config (`.github/workflows/*.yml`, later `.circleci/config.yml`), which is
  committed. It stays readable, deterministic and checked for drift in CI.
- In CI, the same prebuilt `cigen` binary (released binaries, baked into base Docker images) runs in a cheap planner job:
  it hashes each job's inputs, asks a pass-record store which jobs already passed, and the generated config never starts
  a runner for those.
- Locally, agents get answers in a second without pushing: `cigen plan`, `cigen explain <job>`, `cigen expand <job>`.

Coding agents now write nearly all CI config, and they keep hand-writing "skip jobs whose inputs already passed" (232
public pull requests in 215 repositories between September and December 2026, many signed by Claude Code). Each copy is
a few hundred lines of hashing, cache markers and trust rules, and its bugs are silent: a missed input turns a real
failure into a green check. cigen should be the shared, tested implementation.

"Write once, run on any provider" is no longer the headline. Agents translate YAML between providers in minutes, and
GitHub Actions YAML runs on Blacksmith, Depot, Namespace, Forgejo and (in preview) CircleCI. Multiple providers remain a
useful escape hatch.

## Principles

1. **Inputs you can't forget.** A job declares its source files. cigen adds the rest itself: toolchain pins
   (`rust-toolchain.toml`, `.ruby-version`, `.tool-versions`, `packageManager`), lockfiles, image digests, and the job's
   own definition plus every script it calls (job fingerprints).
2. **Skipped jobs never start.** One planner job computes every hash with one batch lookup. Jobs that already passed get
   no runner. A final aggregator job counts "skipped" as passed for required checks. On CircleCI the plan becomes a
   setup workflow with a continuation.
3. **Never skip on doubt.** If the pass-record store is unreachable or returns garbage, everything runs. Skipping is an
   optimisation and must never fail or block a build.
4. **Trustworthy pass records.** Fork pull requests can't write them. A forced rerun never needs caches deleted by hand.
5. **Readable, deterministic output.** Generated files are committed and byte-for-byte reproducible. Provider features
   cigen doesn't model stay available as escape hatches and are passed through untouched, never dropped.
6. **Fail fast with a fix.** Unknown keys are errors with a suggestion. Errors are available as JSON and say what to do
   next. No silent defaults.
7. **Built for agents.** Docs as plain Markdown with `.md` copies and `llms.txt`, an `install.md` an agent can be pointed
   at, skills shipped with the CLI, a strict published JSON schema, and `cigen adopt` to propose a config from existing
   workflows.

## Pass-record stores

Pluggable behind one trait, with the GitHub Actions cache as the zero-setup default:

- GitHub Actions cache (exact-key markers; limited by branch scoping and 7-day eviction).
- Redis, S3/R2 and other self-hosted stores.
- **A free hosted store on visualci.com.** Sign up for a free VisualCI account with GitHub and create an API token.
  Every key is scoped by account, so accounts can't overwrite each other's records. Records hold hashes, job names and
  who wrote them (ref, commit, run link), never code. It fixes the GitHub cache's problems: visible across branches, no
  7-day eviction, batch lookup, and history that answers "why did this run?". The protocol is open so anyone can run
  their own.
  Signed in, the account has a page showing recent records and usage, with **Purge all** (the next run starts fresh)
  and purging by job, path or key prefix.

## Config: one schema, two layouts

Decided December 2026.

- **One schema.** A config is one document. `cigen.yml` holds all of it; `.cigen/` is the same document split into
  files, which the loader merges back into that shape before anything reads it: `config.yml` (and `config/*.yml`
  fragments) for the top level, `workflows/<name>.yml` or `workflows/<name>/config.yml` for a workflow's settings,
  `workflows/<name>/jobs/<job>.yml` for jobs, `commands/<name>.yml` for commands. A repo with both layouts, or a key
  defined in two files, is an error.
- **Strict.** Unknown keys are errors that name the file, the key and the closest valid key. Keys for features that
  were never built (`docker_build`, `architectures`, `resource_classes`, `vars`, `caches`, `output_path`, `dynamic`)
  are errors too, until a module implements them.
- **Escape hatches per provider.** Anything only one provider understands goes in a `github:` or `circleci:` block, at
  the top level, in a workflow or in a job. When cigen generates for a provider, that provider's block is merged in as
  if its keys were written beside it, untouched; other providers never see it. GitHub's `on:`, `permissions` and
  `concurrency` live in the workflow's `github:` block; CircleCI's `resource_class`, `parallelism`, `parameters` and
  `orbs` in `circleci:` blocks.
- **Names.** `needs` for dependencies, `inputs` for what a job's result depends on (globs, or `@group` references),
  top-level `input_groups`. `requires`, `source_files`, `source_file_groups`, `skip_if`, `trigger`, `runner` and the
  `environment` alias for `env` are removed.

```yaml
# cigen.yml
provider: github
input_groups:
  rust: ['src/**/*.rs', 'Cargo.toml', 'Cargo.lock']
workflows:
  ci:
    github:
      on: { pull_request: {}, push: { branches: [main] } }
    jobs:
      test:
        image: rust:latest
        inputs: ['@rust', 'tests/**']
        steps:
          - run: cargo test
```

## Modules

Modules remove the boilerplate every repo pastes: Rust toolchains and caches, pnpm and Node, Ruby and Bundler,
Playwright, Docker builds with content-based tags, release matrices, deploys, VisualCI uploads. Each module ships its
docs, an agent skill and golden fixtures, and contributes the inputs it knows about (a Rust module adds
`rust-toolchain.toml` and `Cargo.lock`). Modules are listed in a catalogue that CI validates.

## Testing: the mock CI platform

An in-house, test-only CI simulator, so bugs like the constant skip-cache key are caught before users hit them:

- Models the provider behaviour cigen relies on: `${{ }}` expressions, `needs`, `if`, job outputs, cache scoping by
  branch, exact and prefix cache hits, eviction, fork permissions, and later CircleCI's setup workflows and `$BASH_ENV`.
- Runs generated steps as real shell commands and records pipelines, workflows, jobs, cache hits and skips in SQLite.
- Scenario tests assert behaviour across runs ("change only a Rust file: clippy must run"; "a fork writes no pass
  record"; "after a merge, `main` reuses the pull request's results for the same tree").
- A conformance job runs the same scenarios on real GitHub Actions and Blacksmith and compares results, so the mock
  can't drift into encoding our own misunderstandings.
- It stays a test harness: no UI, no scheduler, no remote runners.

## Order of work

1. Clean up (done December 2026): Woodpecker removed, skip key fixed, deterministic output, golden tests, truthful docs.
2. The mock CI harness (first version done December 2026: [MOCK_CI.md](MOCK_CI.md)).
3. One schema in two layouts (above), then automatically derived inputs, then modules.
4. The planner job for GitHub Actions and the pass-record store trait (GitHub cache, Redis, S3, VisualCI).
5. Agent tools: `plan`, `explain`, `expand`, the published schema, JSON errors.
6. First users: cigen's own CI on GitHub Actions, then VisualCI on Blacksmith.
7. The hosted pass-record API in VisualCI.
8. A redesigned homepage on cigen.dev with docs at `/docs/`, agent-friendly throughout.
9. CircleCI parity, then other projects.

## Not building

Runners or compute, Docker layer or dependency caches, build-artifact caches, test selection inside a job, test
analytics, flaky-test tracking, merge queues, local CI runners, or a CI platform of our own.

## DocSpring

cigen began as an attempt to extract and open source DocSpring's Ruby CircleCI generator, which already does
content-hash skipping in a setup workflow, automatic job fingerprints, skip reports and contract tests. That generator
is the design reference for cigen's skipping. DocSpring migrates last, and only if cigen beats its generator on merit,
but everything is built so that migration stays possible: CircleCI setup workflows and continuations, generation-time
conditions, approval jobs, multi-architecture jobs, self-hosted runner routing and per-job contexts must all fit the
model. DocSpring's configuration is private: describe ideas from it, never copy its code or config into this repo.
