# Status

What the code does today, checked against the code in December 2026. Where cigen is going is in
[DIRECTION.md](DIRECTION.md). Keep this file true: when you change behaviour, update it in the same commit.

## What works

- **CLI** (`src/main.rs`): `cigen generate [--config <dir|file>] [--output <dir>]` and `cigen hash` (file-pattern and
  per-job hashes, with a file-hash cache and GitHub output support). Without `--output`, generated files go in the
  project that holds the config, wherever cigen runs. There is no `validate` command.
- **Config loading** (`src/loader.rs`, `src/schema/`): a split `.cigen/` directory (`config.yml`, `config/*.yml`
  fragments merged in, a workflow's settings (`on:`, `permissions`, `concurrency`) in `workflows/<name>.yml` or
  `workflows/<name>/config.yml` but not both, `workflows/<name>/jobs/*.yml`, `commands/*.yml`) or a single
  `cigen.yml`. A config must name its provider (`provider:` in `.cigen/config.yml`, `providers:` in `cigen.yml`).
- **Job graph** (`src/orchestrator/dag.rs`): dependency resolution and matrix expansion.
- **Providers** run as separate binaries spawned over a length-prefixed protobuf stdio protocol (`proto/plugin.proto`,
  `src/plugin/`), with the config converted to protobuf in `src/orchestrator/convert.rs`:
  - `plugins/provider-github`: GitHub Actions workflows. Jobs with `source_files` get a skip flow: `cigen hash`
    computes the job hash, an exact-key `actions/cache` restore finds a marker, the remaining steps are skipped on a
    hit, and a marker is recorded on success.
  - `plugins/provider-circleci`: CircleCI config with a setup workflow and the continuation orb, which skips whole jobs
    using job-status markers in the CircleCI cache.
- **Output is deterministic**: all maps are ordered, and the golden tests check it.
- **Self-hosting**: `.github/workflows/` is generated from `.cigen/` (`cargo run -- generate --config .cigen`). Because
  cigen's own CI tests the commit under review, its `build_cigen` job builds cigen and the provider binaries from source first and shares them as an artifact. Other repos use
  released binaries.

## Tests

- `cargo test --workspace` passes from a clean checkout. `tests/support` builds the provider binaries the integration
  tests spawn.
- `tests/golden_fixtures.rs`: every fixture in `integration_tests/` is generated into a temp dir and compared byte for
  byte with the output committed beside it (`<fixture>/.circleci/`). After an intended change, run
  `CIGEN_UPDATE_GOLDEN=1 cargo test --test golden_fixtures` and review the diff. It also checks that generation is
  deterministic and that split and inline configs generate the same files.
- `tests/skip_scenarios.rs`: end-to-end skip tests. Each generates a GitHub workflow for a throwaway repository, runs
  it in mockci (`crates/mockci`, a GitHub Actions simulator with a cache model; see [MOCK_CI.md](MOCK_CI.md)), changes
  the repository or the clock, and runs it again: an unchanged tree skips, a changed input or job definition runs, a
  failure records no pass, a pass expires after 7 idle days, a pull request reuses `main`'s passes but `main` can't
  reuse the pull request's.
- Unit tests live beside the code; `tests/fixtures/schema/` holds parser inputs.
- Generated files (`.github/workflows/`, fixture output) are excluded from prettier so they stay exactly what cigen
  writes.

## Known problems

1. GitHub Actions skipping happens per step inside a started job, so a skipped job still gets a runner and a checkout.
   The planner job in DIRECTION.md replaces it.
2. Markers in the GitHub Actions cache inherit its limits: scoped by branch (a pull request's pass is invisible to
   `main`), evicted after 7 days unused, one lookup per job.
3. A job's `environment:` is treated as environment variables, so a GitHub deployment environment (`name`, `url`) is
   emitted under `env:` and lost. Seen in `.github/workflows/docs.yml`.
4. `output_path` and `dynamic` in `.cigen/config.yml` are parsed and never used.
5. Templating was removed in the October 2025 plugin rewrite, so `{{ ... }}` in commands passes through literally (see
   the `set_env` command in the `circleci_rails` fixture output).
6. The two config formats use different keys for the same things (`needs` and `requires`, `skip_if` and
   `source_files`).
7. The JSON schemas in `schemas/v1/` aren't used for validation by the CLI; unknown keys are accepted silently.
8. The plugin directory falls back to the compile-time `CARGO_MANIFEST_DIR`, a development path baked into the binary.
9. `plugins/provider-*/src/main.rs` are 1,000 to 1,600 lines each, far over the project's 300-line guideline.
10. The docs site in `docs/` describes features that don't exist and contains images from another project. It will be
    rewritten with the cigen.dev homepage.
11. The GitHub skip flow runs `./.cigen/bin/cigen`, which only cigen's own CI provides. The provider treats a job
    named `build_cigen` specially, by name: every other job gets `needs: build_cigen` and steps that download its
    artifact. Any other repo has nothing that installs cigen there. The plan is prebuilt binaries in base images.
12. Local `act` runs: the CI runner image (`scripts/build-ci-runner.sh`) downloads release assets that the v0.1.0
    release doesn't have, so it can't be built until the next release. With act's default image, jobs in a
    `rust:latest` container can't run JavaScript actions (no Node), so the artifact download fails. On GitHub this works,
    because the runner provides Node to container jobs.
13. The GitHub provider drops the `name:` of `uses:` steps (the docs workflow's `Setup Node.js` step has no name).

## Next

A single config format with automatically derived inputs. See "Order of work" in DIRECTION.md.
