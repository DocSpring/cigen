# Status

What the code does today, checked against the code in December 2026. Where cigen is going is in
[DIRECTION.md](DIRECTION.md). Keep this file true: when you change behaviour, update it in the same commit.

## What works

- **CLI** (`src/main.rs`): `cigen generate [--config <dir|file>] [--output <dir>]` and `cigen hash` (file-pattern and
  per-job hashes, finding the config in `--base-dir` unless `--config` names it, with a file-hash cache and GitHub output support). Without `--output`, generated files go in the
  project that holds the config, wherever cigen runs. `cigen validate [--config <path>] [--format text|json]` loads
  the config and exits non-zero with every problem it found; `--format json` prints
  `{valid, config, errors: [{file, line, path, message, suggestion}]}` on stdout. Every command prints config errors
  the same way (`src/commands/report.rs`).
- **Config loading** (`src/config/`, `src/schema/`): one schema in two layouts. `cigen.yml` is the whole document;
  `.cigen/` is the same document split into files (`config.yml` and `config/*.yml` for the top level,
  `commands/<name>.yml`, `workflows/<name>.yml` or `workflows/<name>/config.yml` for a workflow's settings, and
  `workflows/<name>/jobs/**/*.yml` for its jobs, where nested directories make ids like `build/compile`). Having both
  layouts is an error (a `.cigen/` holding only CI state such as `bin/` or `cache/` isn't a layout), and so is a key
  defined in two files. Both layouts load to the same config and hash the same.
  - The top level, workflow settings and jobs are strict: an unknown key is an error that names its file and path and
    says what to write instead (a close match, a renamed key such as `requires` → `needs`, or a provider-only key
    to move into a `github:` or `circleci:` block). Module parameters are strict too. Commands still accept unknown keys.
  - Steps keep every key they're given. Keys cigen doesn't model (`id`, `shell`, `continue-on-error`, CircleCI's
    `when`) are hashed and passed to the provider untouched; a key can sit beside `run:` or inside it. The GitHub
    provider fails on a key a GitHub step can't have, naming the job and step.
  - Errors are data (`src/config/error.rs`): file, line (for YAML syntax errors), key path, message and suggestion.
    The top level is checked first; then each command, workflow and job on its own, so one bad job doesn't hide the
    problems in the others; then `needs` and input groups across the jobs that parsed. A file that can't be read or
    parsed as YAML stops loading at that file.
  - A config must name its provider (`provider: github`, `provider: circleci`, or a list).
  - Keys: `needs`, `inputs` (globs and `@group` references), top-level `input_groups` (groups may include other
    groups; cycles and unknown groups are errors), `services`, `commands`, `workflows.<name>.jobs`, a job's
    `modules`. `packages` is an error that says to use `modules`.
  - Provider blocks are passed through unchanged: a job's `github:` or `circleci:` block becomes that provider's job
    extras, a workflow's becomes its workflow settings (`on`, `permissions`, `concurrency`), and the top-level block
    goes into the provider's raw config.
  - Job ids are unique across workflows. In a nested job, `needs: [compile]` names a sibling (`build/compile`) when one
    exists.
- **JSON schemas** (`schemas/v1/`, generated from `src/schema/` by `src/schema/json.rs`): `cigen.schema.json` for a whole
  `cigen.yml` (and `.cigen/config.yml`, `.cigen/config/*.yml`), and `workflow`, `job` and `command` schemas for the
  other files of a `.cigen/` directory. They are as strict as the loader: unknown keys are errors except inside
  provider blocks, commands and steps; a job's `modules` list the registered modules and their parameters; only the
  top level allows `$schema`. `tests/json_schema.rs`
  fails when they're stale (refresh with `CIGEN_UPDATE_GOLDEN=1 cargo test --test json_schema`) and checks every
  config in the repository against them.
- **Derived inputs** (`src/inputs/`, `src/commands/needs_hash.rs`): `cigen hash --job` adds, on top of a job's
  `inputs`, the hashes of the jobs it `needs` (transitively, so a changed build reruns the tests that need it), the
  commands it uses (through other commands too), the services it names, the top-level provider blocks, every project
  file its steps name (`sh scripts/check.sh`, `require('./x.js')`, every file of a local `uses: ./action`), and the root
  toolchain pins, lockfiles and `package.json` `packageManager`, every tracked `package.json` (its
  scripts are what `npm run` runs; `src/inputs/packages.rs`), plus each module's resolved parameters, its steps for
  every provider the config names, and the files it contributes. Each rule includes too much rather than too little.
- **Globs** (`src/pathspec.rs`): every glob cigen hashes (job and group `inputs`, module inputs, `hash --pattern`) is
  matched by `pathspec::list_files`, with gitignore's rules: a glob with no `/` matches at any depth (`*.md` is
  `**/*.md`), a leading `/` or `./` anchors it to the root, a glob with a `/` elsewhere starts at the root with `*`
  staying in one directory, `**/` is zero or more directories, and a glob that matches a directory matches everything
  under it. In git that's `git ls-files -z -- ':(glob)<glob>' ':(glob)<glob>/**'` (tracked files only); outside git
  the same globs are applied to the files on disk with `globset`. Any other git error fails the command.
- **Running git** (`src/git.rs`): every git command cigen runs carries `-c safe.directory=<repository root>`, so it
  works in a checkout owned by another user, as in CI container jobs.
- **Modules** (`src/modules/`): a job lists them under `modules:` (`- rust` or `- rust: { components: [clippy] }`).
  Before a provider sees the config, each module expands into ordinary steps around the job's own (after the checkout
  and the skip check, and after the job's steps for CircleCI's `save_cache`). Unknown modules and parameters are errors
  that name the closest one. The registry in `src/modules/mod.rs` is the catalogue; each module's directory holds its
  `README.md` and `SKILL.md`, and `src/modules/README.md` is the generated index. The generated hash step passes
  `--modules-digest`, the digest of the job's module expansions at generation, and `cigen hash` mixes it into the
  hash and warns when its own expansion differs, so a config generated by another cigen never reuses a pass. Modules:
  - `rust`: installs the toolchain `rust-toolchain.toml` names (or a channel) with `rustup`, adds components and
    targets, and caches with `Swatinem/rust-cache` (GitHub) or `restore_cache`/`save_cache` (CircleCI). It adds
    `Cargo.toml`, `**/Cargo.toml`, `Cargo.lock`, the toolchain files and `.cargo/config.toml` to the job's inputs.
- **`narrow_inputs`** (`src/inputs/narrow.rs`, `src/inputs/shell/`): by default every job gets every toolchain
  family's pins and lockfiles (go, java, node, php, python, ruby, rust, terraform), modules or not. With
  `narrow_inputs: true` (top level, or per job, where a job's value wins) a job gets only its modules' families, those
  in its `toolchains` list, the families whose commands it visibly runs, and every family as soon as it runs anything
  cigen can't see into. The shared pins (`.tool-versions` and mise's config files) go into every job either way; the
  `package.json` files only with node. cigen reads run steps (including used commands and local composite actions),
  the shell scripts they run or source, in the directory they run in (`working-directory`, GitHub's `defaults.run`,
  literal `cd`s, and tool options such as `--cwd`, `-chdir`, `--manifest-path`), and, when a Node package manager runs,
  the scripts of every `package.json` in the project; every file it read becomes an input. A family's pins and
  lockfiles count in each directory its commands ran in, and the directories above. Runners (`bundle exec`,
  `gem exec`, `npx`, `rustup run`, `uv run`, `find -exec`, `timeout`, a non-script word given to pnpm, Yarn or Bun)
  are read for the command they run (`src/inputs/shell/family.rs`). Opaque: unknown commands, aliases and actions;
  subcommands that run project code (`cargo run`, `cargo xtask`, `cargo-make`, `go generate`); `sh -c` and
  `bash -lc`; `trap`; commands from variables; commands hidden in arguments or settings (`git rebase --exec`, awk
  `system`, sed `e`, `${X:-$(cmd)}`, `<(cmd)`, `git config core.hooksPath`, `GIT_EXTERNAL_DIFF=`); a `<<` that isn't a
  readable heredoc, or a CircleCI parameter as a command; a `cd` it can't follow (in a subshell, pipeline or
  function, or conditional: under `if`, loops, `case`, `||`, or `&&` once the list ends) before a script or a family
  command; runners that pick packages (`pnpm --filter … exec`); a non-POSIX `shell:`; a Windows runner or one chosen
  by an expression. Each family's choice carries its reason (`FamilyChoice`), ready for `cigen explain`. The family
  files added in PR #26 (`go.mod`, `go.work`, `go.work.sum`, `.terraform.lock.hcl`, `.npmrc`, `.yarnrc.yml`, the
  Gradle and Maven wrapper properties, and mise's other config paths) go into every job by default too, so default
  hashes change once for projects that have them.
- **Job graph** (`src/orchestrator/dag.rs`): dependency resolution and matrix expansion.
- **Providers** run as separate binaries spawned over a length-prefixed protobuf stdio protocol (`proto/plugin.proto`,
  `src/plugin/`), with the config converted to protobuf in `src/orchestrator/convert.rs`:
  - `plugins/provider-github`: GitHub Actions workflows. Jobs with `inputs` get a skip flow: `cigen hash`
    computes the job hash, an exact-key `actions/cache` restore finds a marker, the remaining steps are skipped on a
    hit, and a marker is recorded on success. Generated `cigen` commands pass `--config` only when the config isn't
    `cigen.yml` or `.cigen/`, and the workflow header names the config and the `cigen generate` command.
    - Jobs with a skip flow get cigen from `cigen_install`. By default (`release`) a step downloads the release that
      generated the workflow (its version is baked in) for the runner's OS and architecture, checks it against the
      release's `.sha256`, and puts it on `PATH`; a checksum mismatch fails the job. `cigen_install: { job: <id> }`
      instead makes every other job in that workflow `need` that job and take cigen from the `cigen-bin` artifact it
      uploads. The job must exist and share a workflow with the jobs that skip.
    - A step that names a command (`- setup_db`, `- setup_db: { name: test }`) is replaced by the command's steps,
      through other commands too, with CircleCI's `<< parameters.x >>` filled in from the given values or defaults.
      A missing or undeclared parameter, a `steps` parameter, a command that uses itself, and `<< pipeline.x >>` are
      errors.
    - A job's `services` become GitHub service containers from the top-level `services` definitions (`environment`
      becomes `env`; `ports`, `volumes`, `options` and `credentials` pass through). The services are reachable by
      name from a container job; a job on the runner itself needs `ports`.
    - The top-level `github:` block is merged into every workflow's top level; a key the workflow's own `github:`
      block sets wins (the whole value, not a deep merge).
    - Any step it can't render (a CircleCI step such as `restore_cache`, or a name that isn't a command) is an error
      that names the job and step.
  - `plugins/provider-circleci`: CircleCI config with a setup workflow and the continuation orb, meant to skip whole
    jobs using job-status markers in the CircleCI cache. The setup job can't run yet (known problem 13).
- **Output is deterministic**: all maps are ordered, and the golden tests check it.
- **Self-hosting**: `.github/workflows/` is generated from `.cigen/` (`cargo run -- generate`). Because cigen's own CI
  tests the commit under review, its config sets `cigen_install: { job: build_cigen }`: that job builds cigen and the
  provider binaries from source and uploads them as `cigen-bin`. Other repos use the release install step.

## Tests

- `cargo test --workspace` passes from a clean checkout. `tests/support` builds the provider binaries the integration
  tests spawn.
- `tests/golden_fixtures.rs`: every fixture in `integration_tests/` is generated into a temp dir and compared byte for
  byte with the output committed beside it (`<fixture>/.circleci/`, `<fixture>/.github/`). After an intended change, run
  `CIGEN_UPDATE_GOLDEN=1 cargo test --test golden_fixtures` and review the diff. It also checks that generation is
  deterministic and that split and inline configs generate the same files.
- `tests/skip_scenarios.rs`: end-to-end skip tests. Each generates a GitHub workflow for a throwaway repository, runs
  it in mockci (`crates/mockci`, a GitHub Actions simulator with a cache model; see [MOCK_CI.md](MOCK_CI.md)), changes
  the repository or the clock, and runs it again: an unchanged tree skips, a changed input or job definition runs (so
  does any key of a step), a failure records no pass, a pass expires after 7 idle days, a pull request reuses `main`'s passes but `main` can't
  reuse the pull request's.
- `tests/config_layouts.rs`: both layouts load and hash the same, and the errors for both layouts present, a key in
  two files, unknown and provider-only keys, duplicate job ids and input group cycles.
- `tests/json_schema.rs`: the committed schemas match the types, every config in the repository follows them, and they
  reject keys the loader rejects.
- `tests/github_provider.rs`: what the GitHub provider renders from commands, services and the top-level `github:`
  block, and its errors for steps it can't render.
- `tests/validate.rs`: `cigen validate` reports several problems at once with their fields in JSON, names the line
  of a YAML syntax error, and prints the same text as `generate` and `hash --job`.
- `tests/glob_inputs.rs`: what a glob matches, inside git and outside it (the two must agree): `**/*.md` includes root
  files, `docs/**/*.md` includes `docs/a.md`, `*.md` matches at any depth, `/*.md` only at the root, `docs/*.md` only
  directly in `docs/`, a directory matches everything under it, and `hash --pattern` matches the same way. Each case
  changes a file and checks whether the hash changes.
- `tests/git_ownership.rs`: `cigen hash` in a checkout git treats as owned by another user
  (`GIT_TEST_ASSUME_DIFFERENT_OWNER`), at the repository root and in a subdirectory, matches the hash computed as its
  owner.
- `tests/derived_inputs.rs`: changing a script a step runs, a command the job uses, a toolchain pin or the
  `package.json` script that `npm run test` runs (the root's or a sub-package's) makes the job run in mockci, and changing a used command, a named service, a top-level provider block, a local action, a lockfile or the
  `packageManager` pin changes the job's hash; an unused command or service doesn't.
- `tests/docs_examples.rs`: every YAML example in the docs (`docs/src/content/docs/`) and the README, and the homepage's
  config, is run through `cigen generate`; examples of errors must fail with the error they show.
- `tests/module_scenarios.rs`: a job using the `rust` module installs nothing when it skips, and reruns in mockci when
  a file the module contributes or its parameters change; the generated `--modules-digest` changes the hash; unknown
  modules and parameters fail generation with a fix.
- `tests/narrow_inputs.rs`: in mockci, a narrowed job skips when another toolchain's lockfile changes and reruns
  when its own, a shared pin, a script it runs or a `package.json` whose scripts it runs changes; scripts resolve in
  the step's working directory and after `cd`; an opaque command, a non-POSIX `shell:` or a job that opts out gets
  every family. `tests/narrow_inputs_readers.rs` checks the hash for default working directories, Windows runners,
  CircleCI orb steps, known, unknown and local actions, pins in the directory a toolchain runs in, and the newer pin
  files; the shell reader's unit tests (`src/inputs/shell/tests/`) cover each false skip the review of PR #26 found.
- `tests/module_catalogue.rs`: every registered module has a skill with frontmatter, a README documenting exactly its
  parameters, a golden fixture (`integration_tests/module_<name>/`) for each provider it supports that mockci's parser
  loads, and actions pinned to commit SHAs; the index is generated from the registry
  (`CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`).
- Unit tests live beside the code.
- Generated files (`.github/workflows/`, fixture output) are excluded from prettier so they stay exactly what cigen
  writes.

## Known problems

1. **Derived inputs err towards running but have gaps.** Files that a named script mentions aren't followed, except
   by a narrowed job, which follows the shell scripts it runs. Outside narrowing, paths in steps are looked up from the
   project root, so a step with a different `working-directory` can miss its script. A moving image tag
   (`rust:latest`) isn't resolved to a digest. Toolchain pins and lockfiles go into every job unless it sets
   `narrow_inputs: true`, so by default a `yarn.lock` change reruns Rust jobs.
2. GitHub Actions skipping happens per step inside a started job, so a skipped job still gets a runner and a checkout.
   The planner job in DIRECTION.md replaces it.
3. Markers in the GitHub Actions cache inherit its limits: scoped by branch (a pull request's pass is invisible to
   `main`), evicted after 7 days unused, one lookup per job.
4. Templating was removed in the October 2025 plugin rewrite, so `{{ ... }}` in commands passes through literally (see
   the `set_env` command in the `circleci_rails` fixture output).
5. Resolved (PR #9): the JSON schemas in `schemas/v1/` are generated from the schema types.
6. The plugin directory falls back to the compile-time `CARGO_MANIFEST_DIR`, a development path baked into the binary.
7. Resolved (PR #7, #11): both providers are split into modules under 300 lines.
8. Resolved (PR #19, #22): the README and the docs site described old keys and features that don't exist.
9. Resolved (PR #25): generated workflows had no way to install cigen outside cigen's own CI, where a job named
   `build_cigen` was special by name. They now install the release that generated them (`cigen_install`).
10. Local `act` runs: the CI runner image (`scripts/build-ci-runner.sh`) downloads release assets that the v0.1.0
    release doesn't have, so it can't be built until the next release. With act's default image, jobs in a
    `rust:latest` container can't run JavaScript actions (no Node), so the artifact download fails. On GitHub this works,
    because the runner provides Node to container jobs.
11. Resolved (PR #12): steps kept only the keys cigen models, so `uses:` steps and `run:` strings lost their `name:`,
    and keys such as `if:`, `id:` and `shell:` were dropped (and left out of the job hash).
12. Resolved (PR #15): the GitHub provider dropped steps that use a command and ignored `services` and the top-level
    `github:` block.
13. CircleCI skipping can't run end to end. The CircleCI provider's setup job runs `cigen generate main`, which the
    CLI rejects (`unexpected argument 'main'`), and passes the skip list in `CIGEN_SKIP_JOBS_FILE`, which nothing
    reads. Its image, `cimg/rust:1.76`, has no `cigen` on it either.
14. Resolved (PR #21): generated hash steps ran `cigen hash --config .cigen`, which failed in a `cigen.yml` project.
15. Resolved (PR #21): the generated GitHub workflow header named `.cigen/workflows/` and a `cargo run` command
    whatever the layout.
16. `matrix` expands a job into one job per combination, named `<job>-<value>`, but the values never reach the job's
    steps. On CircleCI a value with a dot (`1.90`) gives a job name (`test-1.90`) that `circleci config validate`
    rejects. The CircleCI provider runs that validation only when the `circleci` CLI is installed, so the same config
    generates on one machine and fails on another.
17. A job's `artifacts:` loads, but neither provider generates anything from it.
18. The install step downloads the release whose version generated the workflow, with the asset names of the
    v0.2.0 release workflow (PR #23). No release has those assets yet, so a workflow generated by an unreleased build
    fails at that step until its version is released. Set `CIGEN_RELEASE_URL` on the runner to use a mirror.
19. The install step's checksum comes from the same release as the archive, so it catches a corrupt or truncated
    download but not a replaced release: it proves nothing about where the binary came from. Possible fixes are in
    DIRECTION.md ("Installing cigen on the runner").
20. Resolved (PR #28): globs were passed to `git ls-files` as plain pathspecs, so `**/*.md` missed root files
    and `docs/**/*.md` missed `docs/a.md` (a false skip). Found converting a real project. Globs now follow
    gitignore's rules (`*.md` still matches every directory; `/*.md` is the root only). The fix changes which
    files many globs match, so most job hashes changed once: every job with `inputs` runs again on its first push
    after upgrading.
21. Resolved (PR #28): when `git ls-files` failed, `cigen hash` silently fell back to globbing the files on disk,
    untracked files and build output included, with different matching rules. In a CI container job the checkout is
    owned by another user, so git always failed ("detected dubious ownership") and the job hashed a different file
    list from the one computed anywhere else. cigen now passes git `-c safe.directory=<repository root>` and fails
    with git's message on any other git error.
22. Resolved (PR #30): a job's hash didn't include the jobs it `needs`, so a change to `build`'s inputs alone left a
    `test` that uses its artifact skipping.
23. A narrowed job trusts a toolchain's own commands to use only that toolchain. Common ways that fails: `pip install .`
    or `uv sync` building a PyO3 crate with cargo, `rails assets:precompile` running yarn, `node build.js` calling cargo
    (napi), Gradle or Maven frontend plugins running npm, and `.cargo/config.toml` runners. The docs list them and
    tell users to name the toolchain in the job's `toolchains`, or opt out.

## Next

More modules: `node`, then Playwright, the Postgres and S3-compatible services and kache, then `ruby`. See "Modules"
in DIRECTION.md.
