# Status

What the code does today, checked against the code in December 2026. Where cigen is going is in
[DIRECTION.md](DIRECTION.md). Keep this file true: when you change behaviour, update it in the same commit.

## What works

- **CLI** (`src/main.rs`): `cigen generate [--config <dir|file>] [--output <dir>]` and `cigen hash` (file-pattern and
  per-job hashes, finding the config in `--base-dir` unless `--config` names it, with a file-hash cache and GitHub output support; `--expect <hash>` prints a warning annotation when a job's hash
  differs from the planner's, and a planned job passes the planner's hash to it; for an `unplanned-<reason>-…` value, a
  job the planner didn't plan, it prints a notice with the reason instead (`cant-hash`, `config-didnt-load`, `planner-not-linux`, `case-insensitive-workspace`, `case-unchecked`), `src/commands/unplanned.rs`). Without `--output`, generated files go in the
  project: the folder that holds the config, wherever cigen runs, or `--base-dir` when given (#421, shared with
  `validate` in `src/commands/project.rs`: a relative `--config` is then read inside it, and without `--config` the
  config is found there); the generated `cigen hash` steps name the config by its path from the project, and the
  project by its path from the output directory, where CI runs them (`--base-dir`, through the provider request's
  `base_dir` and `cigen::plugin::config_file::cigen_flags`, for every generated `cigen` command; `.` when the output
  isn't above the project; #439, `tests/generate_output_project.rs`; an output above the project in git must be its
  repository's root, else `output_not_repository_root`, `commands/project/output.rs`,
  `tests/generate_output_repository.rs`), and a config outside it (or linked from outside) warns that CI's checkout
  won't have it (`config_outside_base_dir`, `tests/generate_base_dir.rs`); an outside config where the project has its
  own at the path the hash steps read is refused (`config_shadowed`: CI would hash the other config's inputs, a false
  skip), and validate refuses and warns the same (`hash_config`, `tests/generate_base_dir_edges.rs`). The header's
  regenerate line retains `--base-dir .` for a config in a folder of the project.
  `cigen validate [--config <path>] [--base-dir <dir>] [--format text|json]` loads the config and exits non-zero with
  every problem it found; it looks every file up in the project `generate` writes for, the folder that holds the config,
  or in `--base-dir` when given (#379, `tests/validate_base_dir.rs`): a config stored outside the repository is checked
  with `--base-dir .`, a relative `--config` is then read inside `--base-dir`, and without `--config` the config is
  found there; a config outside the current directory whose excludes remove nothing gets a `validate_base_dir` hint
  naming that command; it warns about a job's include input that matches no file (`input_matches_nothing`, #449,
  `src/config/unmatched_inputs.rs`, `tests/validate_unmatched_inputs.rs`): a path, with a tracked file of the same name
  (`**/<name>`) as "did you mean", and a glob only when its fixed folder doesn't exist; a file or folder git doesn't
  track yet but doesn't ignore isn't warned about (`cigen::tree`), and an ignored one doesn't count; only
  `validate` lists it. A glob whose folder exists and that matches nothing gets a note instead
  (`input_glob_matches_nothing`, #519, naming the job and the input; none when it matches untracked, unignored files,
  `pathspec::matches_untracked`), which `validate` lists and `generate` prints;
  the patterns that match nothing come from the listing loading the config made, in one pass
  (`CaseCheck::matches_nothing`, `pathspec/case/empty.rs`), and only those are listed again. `--strict` fails a config
  that loads with any warning but that note (`valid: false`); `--format json` prints
  `{valid, config, errors: [{code, file, line, path, message, suggestion}]}` on stdout. Every command prints config errors
  the same way (`src/commands/report.rs`); one run with `--format json` (`generate --format json` included) prints a
  failure as `{errors: [...]}` on stdout instead, each with a stable code (`src/config/code.rs`, names pinned by a
  test; a provider plugin's error is `provider_error` with its own code in `provider_code`; any other failure is `error`). `generate --format json` prints `{files, removed, warnings}`, warnings
  coded through `src/report.rs`. `src/generated.rs` holds the header the core puts in front of every generated GitHub workflow and
  CircleCI config (`stamp`; the providers return them without it), naming the config by its path from the output
  directory, through `..` when outside it, both resolved through symlinks (`source`, `src/generated/source.rs`), and decides which files cigen owns (`mark`, `orphans`): a top-level
  `.github/workflows/*.yml|yaml`, `.circleci/config.yml` or `main.yml` whose header names this config (a CRLF
  checkout included), and a file in `.github/cigen/` carrying the scripts' marker line, kept while another config's
  workflow shares the directory. Before anything is written, `generate` and `--check` refuse a file they would write
  whose header names another config that's still on disk (`claimed`, `src/generated/owner.rs`; code
  `generated_file_owned`, `tests/generate_file_owner.rs`): two configs with a workflow of the same name in one output
  directory. A header naming a config that's gone (moved or renamed) doesn't stop it. Orphans are found before anything is written; a rendered path differing only in case
  is one only when it's another file on disk (not the same device and inode), and nothing behind a symlinked `.github`, `.github/cigen`, `.github/workflows` or `.circleci`, or a
  symlinked file, is scanned or removed (warning `symlink_not_followed`). `generate` removes each owned file it no
  longer writes (an orphan), then any directory under `.github/cigen/` that left empty, and lists them in `removed`.
  `generate --check` (`src/commands/generate/check.rs`) renders in memory, writes nothing, and exits 1 when a file is
  changed (a unified diff, `similar`, CRLF on disk read as LF), missing or an orphan, ending with the
  `cigen generate` command (with the run's `--config` and `--output`, shell-quoted) that fixes them; `--format json`
  prints `{fresh, stale: [{path, kind, diff?}], fix, warnings}`. Tested by `tests/generate_check.rs`.
  A workflow older than its config (#671): `generate` computes each job's definition digest right after loading the
  config (`hashing/definition.rs`: the job's hashed JSON, its workflow's settings and default runner, and the
  commands, services and provider blocks it uses, `inputs::config_entries`; not module expansions, which
  `--modules-digest` covers, nor cigen's version, nor files; folded with the digests of the jobs its hash takes in,
  `never_skips::needed_jobs`, so a job needing a stale one is stale too) and stores it on the job
  (`Job.definition_digest`, proto field 39). Both providers pass it: GitHub's hash step `--definition-digest`, its planner `--github-job
  name:id[=modules]@digest`; CircleCI's job and setup `cigen hash --definition-digest` and `cigen plan --job
  name[:id][=modules]@digest`. `hash_job` computes it again from the checked-out config, and on a difference warns
  (once: an annotation, `::warning title=cigen: stale workflow::`, on GitHub Actions; the used-once warning on stderr
  elsewhere, so in CircleCI's setup output) and mixes a value used once into the job's hash
  (`JobHasher::with_stale_definition`): the job runs, and its pass matches no later run. A job whose definition didn't change skips. An edit to the generated file alone
  isn't seen (`generate --check`, CircleCI's `setup_options.self_check`, which runs `generate --check --fast` and so
  compares every generated file, #1050, unreleased, on main; a file a sparse setup checkout left out is read from git; `commit_on_diff` stages only the stale paths
  `--check --format json` lists, with `git add --sparse`, `tests/circleci_self_check.rs`). Tested by `tests/stale_workflow.rs` (both
  skip modes, a `.cigen/` command, a data file a `.star` reads and a job needing a stale one) and
  `tests/stale_workflow_circleci.rs`.
  `cigen explain <job> [--config <path>] [--base-dir <dir>] [--format text|json] [--matrix <json>]` shows what the job's
  hash covers: its `inputs` with `@groups` expanded and the files each pattern matched, the derived inputs (config parts
  by label, files with their reason: toolchain pin, lockfile, named in a step or compiled in by a source, and patterns
  with theirs: from a module, every `package.json`, or one a step adds, each with its reason and the step that added it
  (`Walk::add_pattern`, #905: listed by `compgen -G`, a glob or a directory a step cigen didn't read names, or a step
  that sources a script or runs `eval`), with the files they match), the jobs it `needs` with their hashes,
  what else is hashed, and the hash. Job hashing lives in `src/hashing/`, and `hash --job` and `explain` both call
  `hashing::hash_job`, so the
  two always agree. `cigen unclaimed [--config <path>] [--base-dir <dir>] [--format text|json] [--check]`
  (`src/unclaimed.rs`) hashes every job (each instance of a cigen `matrix:` job) through `hash_job` with floating
  toolchains unresolved (replay's `Source::Fixed`, so no network) and lists the tracked files none read, the config's
  own files (the `cigen.yml`, or all of `.cigen/`) and the top-level `unclaimed` globs aside; `--check` exits 1 when it
  finds any. A job's hash doesn't cover the top-level config, so `unclaimed` changes none (`tests/unclaimed.rs`). Without `--modules-digest`, `hash --job` uses the modules digest this cigen computes, so a local
  hash equals the CI step's for a config that hasn't changed since it was generated. The jobs a job needs are hashed the
  same way, with this cigen's modules digest, so a job that needs a job with modules got a new hash in CI with #14 (its
  generated step passes no `--modules-digest` for the needed job): a one-time rerun of those jobs, never a skip. For a
  job that runs GitHub's matrix, explain says each entry is hashed in, and with `--matrix` it shows that entry's hash
  (`src/hashing/matrix.rs` mixes the entry into the job's hash, for `hash --matrix` too).
  `hash`, `plan` and `explain` take `--pipeline-value NAME=VALUE` and `--uses-pipeline-value JOB=NAME`
  (`src/hashing/pipeline.rs`): each CircleCI pipeline value a job uses goes into that job's own digest, so the jobs that
  need it change with it too, and a value a job uses that wasn't given makes it unhashable. The CircleCI provider passes
  them from every hash step, recorder and the setup job's `cigen plan` (DIRECTION.md, "Pipeline values on CircleCI").
  `cigen modules list|show <name> [--format text|json]` (`src/commands/modules.rs`) prints the module registry, as
  `src/modules/catalogue.rs` describes it for the generated index too: name, summary, family, providers, the modules it
  requires, parameters with their defaults and meanings, and with `show` the README; an unknown name suggests the
  closest.
  `cigen expand [--config <path>] [--format yaml|json]` checks the config and prints it as one `cigen.yml` document,
  a `.cigen/` directory's files merged the way the loader merges them (comments aren't kept).
  `src/store/` is the pass-record store seam (DIRECTION.md, "The store trait"): the `PassStore` trait, `PassKey`
  (`cigen/<scheme>/<generation>/<job>/<hash>`, checked: no leading zeros, a 64-character lowercase hex hash) and
  `HttpStore`, a client for DIRECTION's HTTP protocol. A lookup goes in batches of 256 keys, 2 seconds per call and 10
  for the whole lookup, without retries or redirects, and any failure (unreachable, too slow, a redirect, a status that
  isn't 2xx, a body that isn't the protocol's, a pass for a key nobody asked about or twice, a scope other than
  `trusted` or `ref`) is an error, which means no passes. A record is refused under events other than the five that may
  record and without an OIDC token; a 429 or `"recorded": false` is `Recorded::No`, and a `recorded` that isn't a bool
  is an error. The token never goes over plain HTTP except to `localhost`, and `Debug` output redacts it. `cigen plan --github-decide
--store-url <url> --hash <name>=<hash>` looks the planned jobs up through it (`plan_github/store.rs`; no token and no
  `GITHUB_REPOSITORY_ID`, or any lookup error, makes every job a miss, with a warning), and `cigen record --store-url
<url> --job <name>=<hash>` (`src/commands/record.rs`) records through it, only under the five events and always
  exiting 0, with a warning for a pass the store didn't keep or couldn't take. With `pass_store: { url, generation }` in the
  config (`src/schema/pass_store.rs`; an HTTPS URL, or plain HTTP to `localhost`, and a GitHub workflow with
  `skip: planner`, or `cigen validate` fails), the planner's decide step looks up through it in place of its cache
  restores, and the gate installs cigen and runs one `cigen record` (`continue-on-error`, only under the five events)
  in place of its cache saves, before the check step. Under `act` (`ACT=true`, #323) neither reaches the store:
  `cigen plan --github-decide` reads no pass (every job runs), `cigen record` records nothing (both match `ACT`
  without case, in `store_env::under_act`, after checking their flags), and the record step has `env.ACT != 'true'`,
  so a local run's pass never skips a job in CI (`act` runs only GitHub workflows, so `--circleci-continue` has no
  guard); both jobs get `id-token: write` (the planner also
  `contents: read`, and `actions: read` with a `cigen_install` job). Without it, generation is unchanged (the goldens),
  and with it no job's hash or definition changes (`tests/github_pass_store.rs`).
  `pass_store: { s3: { bucket, region, endpoint?, prefix?, trusted_branches?, write_environment? } }` keeps the
  passes in an S3-compatible bucket instead (`src/store/s3.rs`, rusty-s3 presigning; config checks give
  `invalid_pass_store`), one object per pass under `<prefix><repository id>/` (`--s3-repository`, from
  the runner's `$GITHUB_REPOSITORY_ID`), so repositories sharing a bucket never read each other's. The planner reads with the repository secrets `CIGEN_S3_ACCESS_KEY_ID` and
  `CIGEN_S3_SECRET_ACCESS_KEY` (as `AWS_*`; no OIDC token, 8 GETs at a time). A pass is a 200 whose JSON names the key
  asked for; 404 and 403 are misses, every key refused fails the lookup with a warning naming `s3:GetObject`, and any
  other answer fails it. The gate names the write environment (`cigen-pass-write` by default, with
  `deployment: false`) and records only on a push to a trusted branch; `cigen record --trusted-branch` checks that too.
  Tests: `tests/s3_store.rs` and `tests/github_s3_pass_store.rs`, and `tests/s3_pass_store_scenarios.rs` in mockci,
  all against `crates/s3fake` (s3s, with SigV4 checks and a read key that can't write).
  `cigen plan --github-hashes` and `--github-decide` (`src/commands/plan_github/`) are a GitHub planner job's two
  steps (each job's hash as an output; `run` or `skip` per job from the lookups, closed under `needs`, through a left-out job whose own `if` decides for
  itself when a running job needs it (`decide::running`; not one that runs only on `failure()` or `cancelled()`, whose
  edges the provider leaves out of `--needs`), with reasons in
  the step summary; "re-run all jobs", `cigen_force` and a `schedule` run plan every job to run; the provider
  declares the boolean `cigen_force` input on a planned workflow's `workflow_dispatch` trigger,
  `planner/force_input.rs`). The plan's outputs for a job are named by its index in the planned jobs' order (`hash_<n>`, `plan_<n>`, `queued_<n>` and the rest, #755): `--github-job NAME#KEY` gives it, `plan_github/keys.rs` renames the job-named outputs to it and refuses two jobs under one key, and the provider's `Planning::output` is the one numbering the plan job, the jobs and the gate use. Errors and warnings still name the job, and cache keys and the merge group's passes file still use its id. `tests/plan_indexes.rs` checks every planner golden, and `docs_examples.rs` every docs example that has a plan, for a job that reads another job's index (`support/plan_indexes.rs`) The GitHub provider generates the planner for a workflow with `skip: planner`
  (`plugins/provider-github/src/planner/`): a `cigen_plan` job (on `ubuntu-latest` unless `planner: { runs_on }` says
  otherwise; its run steps and the gate's say `shell: bash`, so a workflow's `defaults.run.shell` can't change them;
  with `planner: { checkout: sparse }` its checkout is sparse and blobless, `planner/sparse.rs`: the config's folder,
  `.cigen/` and `.github/cigen/` in cone mode, `filter: blob:none` unless the planned jobs share a `filter`, and
  `CIGEN_CHECKOUT_TOKEN: ${{ github.token }}` on the hash step for blob fetches, `tests/planner_sparse_checkout.rs`; off
  by default, as on cigen's own repo the fetches cost more than the checkout saves) hashes the planned jobs, looks each
  up with a lookup-only `actions/cache/restore` (`continue-on-error`, so a failed lookup runs the job), and decides;
  each planned job runs unless its plan is exactly `skip` (`!cancelled()`, so a failed or missing planner runs
  everything), with its own `if:` ANDed on, checks its hash with `--expect` and outputs it, and ends with a
  `cigen_passed` step (`if: success()`); an unplanned job that needs a planned one, directly or not, gets the same
  condition without the plan (GitHub's implicit `success()` covers every ancestor, so a failed planner would skip it);
  and `cigen_gate` (on the planner's runner, `if: always()`, needing every job and `cigen_plan`; its job `name:` is the
  workflow's `planner: { gate_name }` when set, checked in `src/config/gate_name/` against every check name a job of any workflow is generated with, case ignored,
  `collisions.rs` from `orchestrator::after_checks::check`, with `cigen_` reserved, so a project's existing required
  check can name it; a workflow's `planner:` resolves key by key over the top level's) runs
  `cigen gate-check` (`src/commands/gate_check.rs`), which fails on any job that failed or was cancelled
  (a cancel turns jobs that hadn't started into `cancelled`, as observed on GitHub) or skipped against its skip rule
  (`src/gate.rs`, each job's own rule decided at generate time: `if` when its own `if` may be false with every need
  passed, `plan` for a planned job, which may skip on a `skip` plan, `never` for a left-out job; with it, the jobs it
  needs among the gate's, and which of their skips explain its own). `src/gate_condition.rs` parses the job's own `if`
  and evaluates its status functions with every need passed and with one skipped, trying each other operand both ways
  (every assignment of up to 12; past that, Kleene's logic, which can take a tautology such as `x || !x` for a
  condition that may be false, and so excuse a skip). A status function inside an operand it can't see into
  (`failure() == false`), or an `if` it can't parse, is a generate error. At run time a skip is also explained by a
  need that failed or was cancelled, or that skipped for an `if` in that run (its own or inherited); a need that ran
  explains nothing, and one its plan skipped explains nothing either for a job the planner guards (a planned job, or
  one after a planned job, whose `if` doesn't call `failure()`, `always()` or `cancelled()`): its clauses read only
  its needs. Any other job keeps GitHub's own `success()`, which reads every job it depends on, directly or not, so a
  skip anywhere up the chain explains its skip, a plan's skip too (`*`). A job whose own `if` is still true when a
  job before it skipped (`!`: `always()`, `!cancelled()`, `!failure()`) runs past skipped jobs, so only a failed or
  cancelled one up the chain explains its skip. A skip behind a failure is reported through the failure, every other
  unexplained skip beside it. The planner's own result (`CIGEN_GATE_PLANNER`) is never judged, but when it failed it
  explains the skip of a `*` or `!` job with a planned job up its chain (or planned itself), as GitHub's `failure()`
  and `success()` read it (`tests/gate_planner_crash.rs`). The planned jobs are named in the command (`--planned`),
  never read from the environment, which a workflow's own `env:` can add to. The jobs' results reach it through one
  variable, `CIGEN_GATE_RESULTS` (`${{ format('{0},{1},…', needs.<job>.result, …) }}`, in `--job` order; a list of
  another length fails the check rather than pin one job's result on another), and the plans through another,
  `CIGEN_GATE_PLANS`, the planner's `plans` output (every plan as one JSON object, written by `--github-decide`): only
  a `--planned` job reads its plan, and a stand-in reads its job's through `--plan-of`. Plans that aren't a JSON object
  fail the check; none at all (a planner that made no plan) mean no plan. The gate installs cigen for it in both recording modes
  (`if: !cancelled()`, `continue-on-error`, an `id` each), and the check fails, saying so, unless every install step's
  `outcome` was `success`: a cigen already on the runner's `PATH` never stands in for one that failed to install
  (`tests/gate_unexplained_skip.rs`). It records and saves the pass of each planned job
  that succeeded and output `cigen_passed=true` (a failed job with job-level `continue-on-error` reports `success`),
  under the hash the job output, on the recording triggers only. Each planned job also outputs `cigen_unplanned=true`
  when its plan output is empty, and the gate's first step (`continue-on-error`, never part of the check) prints a
  `::warning::` and a step-summary note when `contains(needs.*.outputs.cigen_unplanned, 'true')`: the planner failed,
  was cancelled, timed out or never ran. Real GitHub runs cover only the crash case and a planned run
  (cigen-dev/gate-warning-probe runs 47586567789 and 47586566770: an empty output is left out of `needs.*.outputs`);
  the timeout and never-ran cases are mockci's. CircleCI's setup job prints a warning when
  `cigen plan --circleci-continue` fails and it continues with every job. With several planned workflows each gate is
  `cigen_gate_<workflow>`. The planner and the gate run on `ubuntu-latest`, or on the runner a workflow's
  `planner: { runs_on }` names, else the top-level one's (`src/config/planner_runner.rs` refuses a label that names macOS
  or Windows anywhere, expressions and container images, and a `planner:` nothing uses). The planner must be Linux on a
  case-sensitive filesystem: one that sees fewer files than a job (a case-insensitive checkout) could skip a changed
  job, so `cigen plan --github-hashes` on a runner whose `RUNNER_OS` isn't Linux, or whose workspace folds case (it
  writes a probe file and looks it up in other case), warns and gives every job a hash no pass has, naming which refusal
  (`plan_github/linux_only.rs`). The gate saves rather
  than the jobs because the Actions cache's version hashes the compression method (zstd or gzip, by what the runner
  has), so a marker saved from a container without zstd would never match the planner's lookup. The planner leaves out,
  and always runs, jobs with `skip: in_job`, jobs with no inputs or with a need that has none, directly or through other jobs, jobs that run GitHub's own matrix from an expression, with `continue-on-error` or with a runner, container, image or service that reads `matrix` (`src/planning/matrix.rs`), jobs whose checkout
  gives other files than its own (`src/planning/checkout.rs`: options that don't change the files, such as
  `persist-credentials` or a positive `fetch-depth`, never count; `lfs` and `filter` are shared by the
  planner's checkout when every planned job sets the same literal values, and leave out the jobs that set any when
  they don't; `ref`, `path`, `repository`, `github-server-url`, `sparse-checkout`, `fetch-depth: 0`, `fetch-tags: true`,
  `clean: false`, a shared option from an expression or an unknown option always leave a job out, since the planner
  would hash another commit or tree than the job reads; `tests/planner_checkout_options.rs`; a job with `submodules`
  is planned like any other: its hash reads every submodule's pin, `inputs::derive`, so moving one runs it), jobs with a run on a Windows runner that isn't one of GitHub's hosted images (a self-hosted label, a larger runner, any `runs-on: { group }`), a hosted Windows job that names `autocrlf`, `core.eol` or `GIT_CONFIG_*` in a step, its `env` or a `github:` key (a workflow-level `env` setting one isn't seen, but it's in the job's hash), or a run on a runner cigen can't resolve and whose job doesn't state
  `runner_platform` (`src/planning/os.rs`; `runner_platform` fills in the runs `cigen::schema::runner_platforms` can't
  resolve, through `cigen::schema::with_stated`, for the planner, `cigen_install` and replay alike; checked in
  `src/schema/github_runner.rs`, where a container job may state only Linux, and a stated platform is refused only
  where the labels fix the architecture by the planner's own test (`Job::github_arch_fixed`, `runner_arch_fixed`) or
  where it contradicts the OS they say; a larger runner's own label (`ubuntu-24.04-8core`, `ubuntu-24.04-arm-8core`)
  says its OS but no architecture, since `platform::hosted_arch` reads only GitHub's image names, and `with_stated`
  fills in the stated architecture, `tests/planned_runner_arch.rs`; a container job on an expression runner
  counts as unresolved, since cigen can't tell its architecture, so it may state one; what the runner resolved to is
  hashed,
  `--runs-on` from `${{ toJSON(expr) }}` in the planner's and each job's hash step (`src/hashing/runs_on.rs`,
  `plugins/provider-github/src/runs_on.rs`, keyed by config id, or by generated name for a cigen `matrix:` instance,
  `Job::matrix_instance`), a runner reading other contexts than `github`, `vars` and `inputs` leaves the job out
  (`UNEVALUATED_REASON`), `cigen generate` refuses a stated runner reading `vars` when a job whose hash covers it
  (itself, or one needing it transitively) has a GitHub `environment`, whose variables replace the repository's
  (`environment_error` in the provider's `runs_on.rs`, both skip modes; `tests/runner_platform_environments.rs`), and
  the job's first step fails it on another platform;
  `tests/planner_runner_platform.rs`; `src/planning/os.rs` is shared with
  `cigen plan`: a job on a GitHub-hosted Windows image (`windows-latest`, `windows-20xx`, `windows-11-arm`,
  `schema::hosted_windows`: no container and no runner group) is planned: cigen hashes a file by its object
  ID with the settings that decide its checkout bytes (`hashing::files::objects`), so the planner hashes it, and the
  jobs it needs, with that runner's settings (`HOSTED_WINDOWS_CHECKOUT`, `core.autocrlf=true`, in a file hasher of
  its own, `FileHasher::for_hosted_windows`; the provider passes `--github-windows-job`, the local plan asks
  `planning::on_hosted_windows`), and its CRLF checkout hashes to the plan's hash (`tests/hash_hosted_windows.rs`,
  `tests/planner_hosted_windows.rs`); a runner whose settings differ hashes to something else in the job's own run
  and records under it, so the plan runs it; any other Windows runner checks its own pass), and the `cigen_install`
  job; the planner runs every job those need, so a Linux job that a self-hosted Windows job needs never skips. Each
  core and filter config key is hashed once, at its last value, as git reads it (macOS sets `filter.lfs.*` in its
  system and global config). A job under the planner that runs GitHub's own matrix on more than one OS (its runner
  reads `matrix`, so the planner would leave it out) is split by the loader into a cigen `matrix:`, a job per entry
  (`config::split_matrix`, right after lowering, so every command sees the parts): each part's GitHub `name:` gives
  the check name GitHub gave its entry (`schema::named_entries`: a combination shows its dimensions' values, an
  `include`-added entry its own keys, in order; a `name:` with an expression as written, otherwise `<name or
  generated id> (<values>)`, probed on GitHub), `strategy` goes (and `fail-fast` with it), and `needs` on the job
  reaches every part. It leaves the matrix whole when the job has `outputs`, a job that needs it reads its `needs`
  context (in an expression: each `${{ … }}`, closed by the first `}}` outside a quoted literal, and every `if:`; any `needs` there is a read, spaces allowed, but
  `needs.<another id>`, matched as a whole id, so `needs.test-mypy` isn't a read of `test`; the warning then points
  at `cigen_gate` or `after`, `Unsplit::fix`), a part has a step or key strict inputs refuse (a multi-command `run:`
  with no `shell` on a Windows part is PowerShell; `split_matrix::keep_whole_where_refused`, on every load, so
  `generate` and each job's hash see the same jobs; the warning suggests `shell: bash` or `trust_inputs`. A part
  that becomes refused without a regenerate hashes differently, `tests/matrix_split_stale.rs`), the job reads `strategy.`, its
  `strategy` sets anything but `matrix` and `fail-fast`, its entries show different keys in their check names
  (unless its `name:` has an expression, which GitHub uses as written), a value isn't text, a whole number or a
  boolean, a key is one a cigen matrix reads (`stage`, `job_name`, `job_name_suffix`), two entries would get the
  same job id once sanitised (`3.12` and `3_12`), or substituting an entry fails; `cigen generate` and `cigen validate` then warn with the reason
  (`mixed_os_matrix`, `planning::warnings::mixed_os_matrices`, from `CigenConfig::unsplit_matrices`;
  `tests/matrix_split.rs`, `tests/mixed_os_matrix_warning.rs`). A runner group without `labels` resolves to no
  platform (`schema::runner_platforms`), as it can hold Windows or self-hosted runners. When it can plan none of a workflow's jobs, the workflow gets no planner, and
  `cigen generate` and `cigen validate` warn with each job's reason (`src/planning/warnings.rs`). It also leaves out
  a job whose own `if:` calls `failure()`, `always()` or `cancelled()`, keeps that `if:` as written, and doesn't run
  its needs for it (a `failure()` job fires when `cigen_plan` crashes, as it's an ancestor), except a downloader
  (`actions/download-artifact`) whose `if:` calls `always()` or `!cancelled()`, never `failure()` or a bare `cancelled()`
  (`planned_despite_status`, issue #240): it's planned, its `if:` becomes its own `&& plan != 'skip'`, so the plan's
  closure runs the jobs it downloads from whenever it runs, and the gate records its pass only when every job it
  waits for, directly or not, passed in that run (`Planning::needs_passed`; a need skipped by its own `if:` or after a
  failure blocks it, and a plan skip can't occur, as the closure runs them all), never on a failed, cancelled or
  missing producer's output. The one need that may be skipped runs only on failure or cancel (`if:` of nothing but
  `failure()` and `cancelled()`, `runs_only_on_failure_or_cancel`): it skips on every green run. A downloader whose
  `if:` can't be true on a green run (`failure()`, a bare `cancelled()`: `runs_when_needs_pass`) stays out, as it would
  never record and its producers would run on every push. In the job, a job whose `if:` decides for itself records only
  when every direct need succeeded (`SkipFlow::record_only_when_needs_succeeded`), and never when another such job is
  among the jobs it waits for (`SkipFlow::never_record`), since `needs` shows only direct needs' results. Under the
  planner, a left-out `always()` job whose needs the plan skipped records nothing in the job either (a plan skip reads
  as `skipped`): it loses its in-job skip, never a false one. A `success()` in a
  planned or guarded job's `if:` is replaced by the planner-aware need clauses, since GitHub's is false when the plan
  skipped a need. Those clauses read only direct needs, so for each need whose `if:` decides for itself the job also
  needs a generated `cigen_behind_<need>` job and checks it was skipped (`planner/behind.rs`, #272): such a need can
  succeed after a failure behind it, and GitHub's `needs` context shows only direct needs. The check job needs every
  job behind the need (never `cigen_plan`, so a failed planner still runs everything), runs only when one of them
  failed or was cancelled, and fails; a plan-skipped job reads `skipped` and passes. One job per need keeps the `needs`
  and `if` after it short however wide the workflow. Each instance of a
  cigen `matrix:` job is planned on its own (`--github-matrix <name>=<entry>` passes its entry). The planner and each
  job resolve a floating Rust channel separately, so a release between the two (or a fetch only one of them could
  make) gives the job a different hash: it warns (`--expect`), runs, and records under its own hash. (PR #90.)
  `cigen plan [--workflow <name>] [--format text|json]` with none of the CI flags (`src/commands/plan_local.rs`,
  `src/planning/local.rs`) plans GitHub workflows locally, read-only, with no store: the jobs come from the
  provider's own path (`orchestrator::expand_instances`, the modules, `config_to_proto`), the planned set from
  `cigen::planning::unplanned_reason`, which the GitHub provider now calls too (with the job-condition parsing in
  `cigen::planning::condition`), and the hashes from `job_hashes`, as `--github-hashes`. Each job is `looks_up` its key
  (with the planned jobs that need it as `runs_if`, through any job whose own `if` decides for itself but for one
  that runs only on `failure()` or `cancelled()`, as
  `decide::running` closes the plan), `runs` (with the reason: never planned, can't hash, or a job that
  always runs needs it, closed under `needs`, or a workflow that runs only on `schedule`), or `decides_itself`; never
  "skips". Keys come from `cigen::planning::pass_key`, which the provider's lookups use too. A job with GitHub's own
  matrix shows no hash. It warns outside a git repository and when tracked files differ from the last commit (CI hashes
  the commit). A config without the `github` provider, `--pipeline-value`, and the CI planner's flags without
  `--github-hashes` or `--github-decide` are errors. CircleCI's setup plan isn't previewed yet. A forced run or a
  re-run of all jobs runs everything; the local plan can't know of either, and the docs say so.
  `cigen plan` (`src/commands/plan.rs`, `plan_circleci/`) writes job hashes to files (`--hash-dir`) and the CircleCI
  config to continue with, without the jobs whose passes were found, closed under `requires`, dropping approvals nothing
  left waits on, keeping the gate, written as JSON so CircleCI's YAML 1.1 reads every string as written
  (`--circleci-continue`; with `--hash-dir`, a pass counts only if it holds the job's current hash). Both fail open: a
  matrix entry, one name for different jobs in two workflows, a `requires` the plan would leave dangling, or a plain
  scalar YAML 1.1 reads differently (`src/yaml11/`, with saphyr-parser for scalar styles) means the config continues
  unchanged. A gate must be `cigen_gate` or `cigen_gate_<workflow>` and carry `CIGEN_GATE_JOBS`; job ids starting with
  `cigen_` are config errors. The CircleCI provider's setup job calls both.
  `cigen analyze [--format text|json] [--rule <id>]... [--path <file>] [--finding <id>]... [--baseline <file>]
[--write-baseline [--prune]] [--fail-on-new] [--fix <id>]... [--fix-safe]` (`src/analyze/`, `src/commands/analyze.rs`)
  reports the CI best practices a repository's GitHub workflows miss, for any repository, cigen or not. It reads
  `.github/workflows` from disk: regular files inside the root only (no symlinks), at most 1 MiB, UTF-8, one document,
  job ids GitHub accepts; anything else is `unreadable` and fails `--fail-on-new`. Rules are data
  (`analyze/rules/<id>.yml`, embedded by `build.rs`): CEL conditions (the `cel` crate, without chrono) over
  string-valued facts (`repo`, `workflow`, `job`, `step`; `src/analyze/facts/`), and `set`, `remove` and `pin` edits.
  Rule prose (`title`, `why`, `evidence.text`, `fix.prompt`) is fixed words: a `%{` template there is an error, so the
  repository's text reaches an agent only in data fields. cigen places edits by line from saphyr-parser spans
  (`src/analyze/positions.rs`, `edits/place.rs`), keeping comments, then checks each one (`edits/check.rs`): the result
  must parse to the original with exactly that change. An edit inside one job is placed and checked on that job's
  lines alone when no anchor or layout can reach across jobs (`edits/local.rs`), so a report stays linear in the
  number of jobs. A finding whose edits can't all be placed (a flow mapping, CRLF, a workflow cigen generated, two
  edits to one path) has none, and is low confidence. Six static rules: `pr-concurrency-cancel` and `pin-actions`
  (high confidence: 20 of 20 hand-read corpus findings right), `pin-reusable-workflows` (high: a job's `uses:` of
  another repository's workflow by tag or branch, pinned as an action is, by `owner/repo@ref`; #374), `setup-cache` and `job-timeout` (low), and
  `service-health-interval` (prompt only: a service's `--health-interval` above zero, which Docker reads as unset, and under a second, read from the job fact
  `service_health_intervals_ms`, `facts/services.rs`; #335); `checkout-depth`
  was right on none of its corpus findings and waits for a better test (#385). Findings carry an id (`<rule>:<16 hex>`,
  a hash of file, job, step kind and occurrence: no line, no step index, no repository text), evidence with file,
  line, job, step and action, a diff, a prompt, a `verify` (`cigen analyze --finding <id>`, as argv and as a quoted
  command), confidence and assurance, sorted by id; JSON is versioned (`analyze::SCHEMA`). `.cigen/analyze-baseline.yml`
  accepts (id, rule version) pairs, so only others are `new`; `--prune` drops entries only for the rules that ran; it's
  read and written only as a regular file inside the repository, at most 1 MiB (`analyze::baseline`). Reads open the
  file without following a link or waiting on a FIFO (`package.json` and `--fix`'s reads too), and writes rename a new
  file over the old, opening each directory from the root down without following a link (`openat`/`renameat` on Unix,
  `safe_file/at.rs`), so a link or hard link swapped in after a check is never followed, and a failed write removes
  its temp file; the new file keeps the old one's mode (and owner, where allowed), and a new one gets `0666` less the
  umask; replacing needs a writable directory. A workflow file whose name has a hidden character (Cc, Cf, Zl, Zp or
  another Default_Ignorable_Code_Point, as of Unicode 18.0: `text::hidden`) is unreadable; the text report escapes
  them, a baseline's unknown rule names included, and the JSON writes them as `\uXXXX` (an astral one as a surrogate
  pair). A generated workflow's source path goes in `generated_from`, never the prompt, and only when it's a relative
  config path with no `.git` part and no part starting with `-` (null otherwise, with a prompt that says so)
  (`tests/analyze_hostile.rs`). `pr-concurrency-cancel` reads `pull_request_target` as `pull_request`, and fires on a
  workflow group without `cancel-in-progress` (absent or `false`; an expression is quiet), a plain-string group as a
  prompt only (#375, #376). `setup-cache` reads a job's local composite actions one level deep
  (`facts/local_actions.rs`: a regular file inside the repository, never through a link) and is quiet when one caches
  or can't be read (#387). `setup-cache` counts
  yarn only as an install (bare `yarn`, `yarn install`, `--frozen-lockfile`, `--immutable`), and `pin-actions` fires
  only on a path-shaped action and ref.
  `--fix` and `--fix-safe` place every fix before writing, apply those that place and report the rest (exit 1); `pin`
  resolves refs as `cigen hash` does. Rules that need history are listed in `skipped_rules`.
  `cigen replay (<from>..<to> | --last N) [--config <path>] [--repo <dir>] [--workflow <name>] [--no-expiry]
[--no-resolve] [--durations <file>] [--records <file>] [--format text|json]` (`src/replay/`) estimates skipping from git history. It checks each
  first-parent commit out in a temporary worktree (locked with its pid; hooks off, `GIT_LFS_SKIP_SMUDGE=1`), hashes
  every job with `hashing::hash_job` (modules and `needs` included, as in CI), and counts a run as skipped when the same
  job and hash ran on an earlier commit and its marker hasn't gone 7 days unused (by commit date; a hit refreshes it).
  It counts only what generated CI could skip: GitHub workflows whose `on` runs them on every push to the replayed
  branch (`src/replay/triggers.rs`: path filters, tags only, other branches and no `push` are left out and listed,
  unless named with `--workflow`), and jobs with a skip flow (`cigen::skip_flow`). A job whose `github:` block has an
  `if:` that's false on a push, or that replay can't tell (`src/replay/push_condition.rs` reads it as a push to the
  replayed branch whose jobs pass: `github.event_name`, `github.ref`, `pull_request` null, status functions, string
  functions; `github.actor`, job outputs and `vars` can't be told), and every job that needs it, is left out and listed
  (`src/replay/left_out.rs`; a cigen `matrix:` job's `if:` is read per instance after its values are filled in, and an
  instance left out takes out the jobs that need it). In a `skip: planner` workflow a job that would skip counts as
  ran when a running job needs it (not just has it in its `after`), or one the planner leaves out does
  (`src/replay/planner.rs`, from `cigen plan`'s `plan_workflow`, matching its generated names to replay's config ids,
  so jobs in a subdirectory or a stage count). A job left out for its `if:`
  counts as never running, so never passing, and is still planned there: it runs its needs on every push. A workflow
  replay can't read as the planner would (a config `cigen generate` refuses) counts every run at that commit as ran,
  with a note in the report (`src/replay/notes.rs`). A run looks its pass up, and records it only once the commit's runs
  are known (`PassStore::lookup` and `record`, `src/replay/records.rs`): a downloader records as the generated workflow
  does, from the same rule (`cigen::planning::producers::records_when`, which the GitHub provider calls too), so one
  whose producer skipped its steps, or that it can't read, records nothing (#285). Under
  `skip: in_job` each job checks its own pass. Each instance of a cigen
  `matrix:` job counts as a job of its own, hashed with its entry, a GitHub `strategy.matrix` job counts one run per entry
  (dimensions, `include` and `exclude` worked out as GitHub does; one from an expression counts as one and is named),
  and a run that can't run the cigen its skip steps would get never skips (`runs::CigenSource`, with
  `cigen::schema::can_run_build`): with `cigen_install: { job }` a run on another OS or architecture than the install
  job, or every run but a Linux one when cigen can't tell the install job's platform; with the release install, a
  Windows run when the release replay models (`CIGEN_REPLAY_VERSION`, else its own version) is older than
  `FIRST_WINDOWS_RELEASE` (0.2.1). Windows runs otherwise skip like any other (#45). A `.gitattributes` change doesn't
  rerun a Windows job in replay, though on a runner it can change the bytes checked out. A `container:` job, or one whose image
  is a container image, runs every matrix entry on Linux, so a run counted as Linux here can be a Windows one on GitHub
  in three cases: `image: windows-latest` with a `container:`, `runs-on: windows-latest` with a `container:` (both fail
  on GitHub, which runs container jobs only on Linux), and an image with a tag or a registry such as
  `windows:ltsc2022`, which cigen reads as a container image. A config with no GitHub provider is refused with
  `--config` and left out per commit (replay models only GitHub workflows). A job it can't hash at a commit counts as ran there and is
  listed with the commit. It assumes every run passed and one push per commit, models no pull requests, and its notes
  say which way each assumption moves the number. Progress goes to stderr every 10 commits or 30 s, with the time left
  at the pace so far, and `--records` writes each commit's `CommitResult` as a JSON line, flushed as it finishes
  (`src/replay/progress.rs`). On GitHub it runs in two passes (#885, as CircleCI's does since #884): workers, one
  worktree each and as many as the cores, check commits out and keep each one's config, every run's hash
  (`src/replay/hasher.rs`, `Hasher::Live`, through the same `commit::runs` walk the decisions use) and the GitHub
  jobs it generates; this thread decides each commit in order as its hashes arrive (`src/replay/github.rs`,
  `Hasher::Kept`), so the planner and the records read the kept jobs, not a checkout. Workers run at most four
  commits each ahead of the decisions, so memory holds only a few commits' jobs (`tests/replay_parallel.rs`).
  Ctrl-C or SIGTERM stops it between commits and removes the worktrees; it still reports the
  commits it finished, with `interrupted`, and exits 130. A worktree left by a killed replay is removed when the next one
  starts. Each commit is loaded and hashed inside a `pathspec::Snapshot` (`src/pathspec/snapshot.rs`, opened after its
  checkout and dropped before the next), which reuses git's listings (`git ls-files` for a pattern, the submodule pins)
  and holds the one `CaseCheck` that loading the config (`CaseCheck::relist`) and hashing (`CaseCheck::current`) both
  use, so every job and matrix instance at a commit reads them once; the next snapshot lists afresh, and outside one
  every listing reads git and each load lists afresh. Its memo is thread-local, so `Snapshot` isn't `Send`.
  `cigen hash --job` (`commands::hash::job_hash`), the batch behind `cigen hash --jobs` (`job_hashes`) and the GitHub
  planner's `--github-hashes` each hold one too, from before the config loads until the hashes are done, so the config
  check, the modules and every job share one listing per repository (and its top level) rather than asking git again
  per path: a second job reading the same files starts no more git, and the planner's hash step on cigen's own repo, in
  a sparse checkout, went from 476 git processes to about 125 (`tests/hash_git_processes.rs`). The local `cigen plan`
  (`commands::plan_local`) holds one for its whole run too: without it, loading the config and expanding each job's
  modules asked git about every pom of a Maven project once per job, 10,805 git runs for 6 jobs and 41 poms, and more
  than 15 minutes on Keycloak (`tests/maven_project_scaling.rs`). Each
  commit's JSON lists the hash of every run it hashed (`hashes`), and `tests/replay_snapshot.rs` checks each against a
  fresh `cigen hash` at that commit, through files added, renamed, removed and changed in case. A run with an image by
  tag, an action by tag or branch, or a floating toolchain hashes those as replay models them, so its hash differs from
  a live `cigen hash`. `--config` applies one config to every commit,
  for projects whose history has none, with its modules checked against the replayed repository and then each commit
  (`config::load_for`; a commit they don't fit counts every job as ran, as CI's hash step would fail, and carries
  `module_error`); otherwise commits with no config, or one this cigen can't load, are listed and left out of the
  counts. A floating Rust channel resolves as of each commit's UTC date from `static.rust-lang.org/manifests.txt`, and
  a loose Node version from the release dates in `nodejs.org/dist/index.json` (each fetched once per replay, only when
  a job needs it; `src/replay/channels.rs`), so their jobs rerun after each release; without the list replay fails and
  names `--no-resolve`, which treats them as fixed and says that overstates skips. Under `skip: planner`, the
  planner's rule in `src/replay/planner.rs` (below) lists per job the running jobs it ran for (`ran_for`) and, since
  the plan's `runs_if` leaves `after` edges out, the running jobs with it in their `after` while it skipped
  (`skipped_while`).
- **Stand-ins** (`when_skipped:`, `src/schema/when_skipped.rs`, #545, GitHub only): steps that run in a job's place
  when it skips, with `checkout: true` to check out first (off by default). Under the planner the provider adds
  `cigen_skipped_<job>` (`plugins/provider-github/src/stand_in.rs`) beside each planned job that has one: it needs only
  `cigen_plan`, runs when the job's `plan_<n> == 'skip'` and the job's own `if` holds, and copies the rendered job's keys in
  `cigen::planning::STAND_IN_JOB_KEYS` (`strategy`, `runs-on`, `container`, `env`, `environment`, `permissions`,
  `defaults`, `timeout-minutes`, `continue-on-error`), not its services, outputs or concurrency. The gate needs it and
  judges it under the rule `stand_in` (`src/gate.rs`): a skip is explained only when its job's plan isn't `skip`, so a
  failed stand-in, or one that skipped with its job, fails the gate; a stand-in whose job has an `if` the gate judges
  under `if` is judged under `if` too, since that `if` may skip it. It has no hash, records no pass and saves no
  cache; its steps are left out of the job's hash (`hasher/job_json.rs`). A job that checks its own pass (`skip:
in_job`, or any job the planner leaves out) runs the steps itself, after its own, under its skip step's condition;
  one with no skip flow there is a generate error. The planner takes `--stand-in <job>` and names the stand-in in its
  summary; `cigen explain` names the job that runs the steps (`stand_in` in `--format json`), deciding as the
  generator does (`workflow_planning`). `cigen validate` refuses it (`invalid_when_skipped`,
  `src/config/when_skipped/`) on a job with no `inputs` or with `always_run`, with no steps, and when the expressions in
  its steps, the commands they call or the job keys it takes (and the job's `if`) read `needs` or a step it doesn't
  set, or its steps download artifacts (`download-artifact`, `gh run download`) or use a local action, all lowercased;
  and in a config that generates for CircleCI, which has none yet (#573). The step checks (`always_run` on a step,
  reserved artifact names, a misplaced `trust_inputs`) cover its steps too, and any `trust_inputs` in them is an error:
  cigen never reads a stand-in's steps for inputs (`config/trust_inputs.rs`). The stand-in's steps get
  `CIGEN_SKIPPED_HASH` and `CIGEN_SKIPPED_PASSED_SHA` (#642; `stand_in::add_env`, on the stand-in job's `env` from `cigen_plan`'s `hash_<n>`
  and `passed_sha_<job>`, on each stand-in step when the job's `env` is one expression, generation refusing a step
  whose own `env` is one, or on each in-job stand-in step from the hash step and a `cigen_skipped` step that reads the
  restored marker's second line). Pass markers hold the date and then `$GITHUB_SHA` (`state_paths::record_lines`).
  `cigen plan --github-decide` writes `passed_sha_<job>` for a skipped job with a stand-in
  (`src/commands/plan_github/passed.rs`): the pass store record's `sha`, else the marker the plan job restores after
  the lookup-only lookup only for such a job (`planner/lookup.rs`, `continue-on-error`, read by the hash
  `--github-hashes` left), else this commit when it skips on a merge group's pass; only 40 or 64 lowercase hex
  digits, and nothing when unknown (a date-only marker, a job that saves its own record, a failed restore). None of it
  changes a plan. Tests: `tests/when_skipped_env.rs` (both modes, a date-only marker skipping as before with the commit
  empty, and crafted markers skipping with it empty), `when_skipped_store.rs` (a pass store record's `sha` reaching the
  stand-in), `when_skipped_env_expression.rs`, `plan_github/passed_tests.rs`, and the `github_planner` fixture's
  stand-ins.
- **Order-only needs** (`after:`, `src/schema/job.rs`): jobs that must succeed first and give the job nothing it uses.
  Loading adds them to `needs` (`src/config/lower.rs` `merge_after`), so generation, the hash, the skip flow and every
  generated condition treat them as needs; validation refuses an id in both lists (`needs_and_after`), the job itself
  and an unknown job. The DAG resolves `after` to instances, less any a consuming need or stage need also names
  (`src/orchestrator/dag.rs`). Only the planner's closure changes: `--github-decide` takes `--after JOB=AFTER`
  (`plan_github/decide.rs`, emitted by `planner/plan_job.rs`; an edge that isn't also a `--needs` edge is an error),
  CircleCI's continue plan takes the same flag (`plan_circleci/`, emitted by `setup_job.rs`; an approval in `after`
  still counts as waited on, so it never leaves while the job runs: `plan_circleci/after_tests.rs`), and the local plan
  (`src/planning/local.rs`) skips those edges, each saying why ("`x` is in `y`'s `after`: `y` consumes nothing from
  it"). `cigen explain` lists them apart from needs, and their `NeededJob` carries `after: true`, which is hashed
  (moving a job between the lists reruns the dependent once). On GitHub, a job the planner leaves out that follows a
  planned job gets the planned jobs' condition without the plan (`planner/mod.rs` `guard`), and waits for `cigen_plan`
  whenever that condition reads a planned need's plan: GitHub's `needs` context holds only a job's own needs, so the
  clause would read nothing and the job would never run when its `after` job skipped (`tests/after_left_out.rs`;
  `tests/generated_needs_references.rs` checks the golden fixtures' generated workflows and cigen's own for references
  to jobs not needed, as `needs.x`, `needs['x']` or `needs["x"]`; a reusable workflow caller takes no cigen from the
  install job, so it waits for none, `cigen_from`). After matrix
  instances and modules are expanded for each provider, `src/orchestrator/after_checks.rs` refuses an edge
  (`after_consumed`, in `generate`, `plan` and `validate`) across which it sees consumption: a `needs` context read
  naming the job, or one it can't tie to a job, anywhere in the dependent's config but its other provider's block; a
  download against an upload (by name, `pattern` matching any) or `artifacts:`, in the `after` job or any job upstream
  of it the dependent doesn't need through a consuming need of its own (`producers`: they skip with it); a restore key
  or `restore-keys` prefix that could find a saved key (`after_checks/keys.rs`: text, expressions compared as written,
  unknowns count as matches; CircleCI keys are all prefixes), or a restore that fails on a miss or whose `cache-hit` is
  read when the `after` job saves any cache; the `cigen_install` job; and on CircleCI `attach_workspace` against a
  `persist_to_workspace` in the `after` job or upstream of it (also among `producers`). On CircleCI it also refuses
  (`after_approval`) an approval among the `after` job's `producers`: the continue plan would drop it with the `after`
  job, and the dependent would run unapproved. It accepts one when the `after` job can't skip on a pass
  (`skip_flow` says it always runs, #839). On CircleCI only, an approval in an `after` counts as running with its
  job in that walk, since the plan keeps it. As a backstop for a config generate would refuse (stale or edited by hand),
  the continue plan keeps every approval upstream of a staying job's leaving `requires` (through staying jobs too), and
  adds it to that job's `requires` (`plan_circleci/approvals.rs`, `rewrite::add_requires`). A job the pipeline leaves
  out (`off`) stops that walk, and an `off` approval in an `after` holds nothing back (#839). Consumption it can't see (a
  reusable workflow's steps, an action's own cache or downloads, the API) is documented in `jobs.md`.
- **`after_all`** (`src/config/after_all.rs`, unreleased): `after_all: true` adds to the job's `after`, at load time,
  every other job in its workflow except other `after_all` jobs, `gates: false` jobs, CircleCI approvals, jobs already
  in its `needs` or `after`, and jobs that need or wait for it, directly or not (a cycle). Everything downstream sees
  an ordinary `after` list: generation, both planners (a passed CI job leaves the approval's and the deploy's
  `requires`), the hash and the `after` checks. Neither key is in the job's hashed JSON (`hasher/job_json.rs`); the
  resolved list is. `cigen explain` marks each added job ("added by `after_all`", `NeededJob.after_all`). For the jobs a
  deploy and its approval wait for (a deploy that waits for all of CI). An `after` check that fails on an added job
  says so and suggests `gates: false` or `after_all: true` on it (`after_all_suggestion` in
  `src/orchestrator/after_checks.rs`). `generate` and `validate` warn about an `after_all` job that added nothing
  (`after_all_waits_for_nothing`) and `gates: false` in a workflow with no `after_all` job (`gates_false_unseen`).
  `gates: false` leaves out only the job that sets it, not the jobs that need it. Tests: `tests/after_all.rs`.
- **Default `working_directory`** (CircleCI, unreleased, on main): the project's `circleci: { working_directory }`, else a
  workflow's, fills each job's (and each placed form's) `circleci.working_directory` during lowering
  (`src/config/working_directory.rs`), before input placement reads it, so the two can't drift. The project's and
  workflows' blocks lose the key. Before, the project's value moved placement only (a false skip) and a workflow's was
  dropped. GitHub's `defaults.run.working-directory` had no such drift: the provider writes the project's into each
  workflow. `tests/circleci_default_working_directory.rs`.
- **Constant matrix conditions fold** (#1068, unreleased, on main): after a cigen `matrix:` instance's values are filled
  in, a step `if:` that a small grammar reads as constant (string literals, `true`, `false`, `==` case-insensitively,
  `!=`, `!`, `&&`, `||`, parentheses; `orchestrator/matrix_fold.rs`) is folded in `matrix::substitute`: always true
  drops the `if:`, always false drops the step, so the instance hashes only what it runs. The job's `github: { if: }`
  folds only when true, so a job that never runs stays there for its dependents and the gate. `tests/matrix_conditions.rs`.
- **`default_branch`** (#1087, unreleased, on main): the top-level `default_branch:` (default `main`, checked as a
  branch name git accepts, `config/lower/default_branch.rs`) goes to the providers as `CigenSchema.default_branch`.
  The GitHub default trigger pushes to it (`default_on_value`); CircleCI's pass lookup, `trust_branch_passes`' gate and
  the outputs restore fall back to it (`CircleciContext::default_branch`); `cigen replay`'s default trigger reads it.
  `cigen validate` warns `default_branch_unset` when `origin/HEAD` names another branch and it's unset
  (`config/default_branch.rs`). A module's unset `save_branch` on CircleCI is `default_branch` (#1090, unreleased, on main:
  `modules::Context::default_branch`, and `SaveBranch::Default` holds it). The branch is in the generated CircleCI
  cache steps, which the modules digest covers, so changing `default_branch` reruns the job
  (`tests/module_save_branch_default.rs`). `changed_from_main` compares with `main` by name. `tests/default_branch.rs`.
- **`trust_branch_passes`** (#1075, unreleased, on main, CircleCI only): `circleci: { trust_branch_passes: "<why>" }`
  adds a lookup to the setup job, in a `when` on `main`, that restores a pass under any branch's key for the same hash
  (`passes::lookup_step`). Its value must be the reason, as `trust_inputs`'s is. `config/lower/checks.rs` refuses it in
  the `github:` block, and the plugin refuses it beside a `pass_store`. mockci's `when`/`unless` model `equal`.
  `tests/circleci_trust_branch_passes.rs`.
- **Placements** (`placements:`, `when_placed:`, #863, unreleased, on main, CircleCI only): a job's other forms, by
  placement name (`schema/job_placements.rs`). `config/placements.rs` `place` swaps the job for its form: the form's
  `needs`, `after`, `steps` and `circleci` replace the job's, `needs` takes the job's own in as well for the hash
  (`Job.placed_needs` holds the form's own, for `requires`), and `Job.placed` puts the placement's name in the
  definition. `cigen hash --placement` places before hashing. `generate` writes each form's digest
  (`Job.placement_digests`, from a placed copy of the config) and each form as a job definition of its own,
  `<job>__<placement>` (`convert.rs` `placed_forms`, `JobDefinition.placement`; the definition keeps the job's id, so
  its hash file, pass key and gate marker are the job's), with no workflow entry, gate check or recorder. `check`
  refuses what a form can't do (`invalid_placement`), parallel forms included (no recorder for them yet). The setup
  job's "Place jobs" step (`provider-circleci/src/placements.rs`) runs `cigen plan --circleci-place`, which runs the
  command with a five-minute limit and writes the valid choices (`plan_circleci/placements.rs`), unless the
  `force_default` parameter is set. `--hash-dir` and every `--circleci-continue` (the "every job" ones too) take
  `--placements` and `--form <job>=<placement>@<digest>:<requires>`. The hash step hashes a placed job as its form.
  The continuation copies the form's definition under the job's name, sets its entry's requires, drops the job's
  recorder, sets the gate to one marker and drops the job's order-only edges. Unplaced `when_placed` jobs join the
  plan's `off`; placed ones get `CIGEN_PLACED_JOBS`, which names only the placed jobs the plan keeps (#1074,
  unreleased, on main): `continuation::continue_config` places again without the skipped ones and plans once more, so
  a `when_placed` job with none left joins `off`. A config it can't place continues in the default forms. A
  `when_placed` job's `forced` form (`placements::FORCED`, #964) is generated like any form, but the place step never
  offers it to the command: with `force_default` set, the step writes `<job>=forced` for each such job into the
  choices file in place of an empty one, so the hash step and the continuation put the form in the job's place, and
  `when_placed` keeps a job that is itself placed. `check` allows `forced` only as a `when_placed` job's one form, with
  `force_default` set and no GitHub provider. Tests: `tests/placements.rs`, `tests/placements_circleci.rs`,
  `tests/placements_forced.rs`, the module's unit tests. A placements command the shell couldn't run (126 or 127) fails
  the setup job (`placements::COULDNT_RUN_EXIT`, `tests/placements_circleci.rs`); every other failure warns.
- **Waiting whatever the result** (`after_all: finished`, `after: { jobs, when: finished }`, #846, unreleased, on
  main): `src/config/finished.rs` reads both forms before the job is parsed, writes back the plain `after_all: true` and
  `after` list, and sets `Job.after_finished` and `gates: false`. Its `check` refuses `inputs`, `skip`,
  `changed_from_main` and `gates: true` on such a job, and any job that needs it or waits for it. CircleCI requires each
  `after` job `terminal` (`requires_item` in `plugins/provider-circleci/src/main_config.rs`). GitHub's `if:` becomes
  `!cancelled()`, a success check for each job it `needs`, then the job's own `if` (`finished_condition` in
  `src/orchestrator/convert.rs`); the planner reads that `if` as one that decides for itself, so it never plans the
  job. Neither gate waits for it or checks it (`JobDefinition.after_finished`). Tests: `tests/after_finished.rs`.
- **Images built in the workflow** (`image_output`, `image: { built_by }`, `src/config/built_images/`, unreleased,
  CircleCI only): a build job names the image it pushes, `{ name, tag }`, its tag made of `{hash}` (the job's hash),
  `{arch}` (`amd64`, or `arm64` for an Arm `resource_class`) and `{NAME}`, a named command input's output. Loading
  reads `image: { built_by: <job> }` (the same id or a sibling in the workflow, with `image_output`), puts the build
  job in the job's `after`, writes the image with a placeholder tag and the template into the build job's environment
  (`CIGEN_IMAGE_TEMPLATE`, `CIGEN_IMAGE_INPUTS`). A matrix build job, a bad tag or placeholder, an unknown job or the
  GitHub provider are errors, and so is a consumer of a build job with `run_if_flag` that doesn't wait for the same
  flags (`built_by_errors`, `src/config/flags.rs`), since `after` alone would let it run without the build. The hasher doesn't look the consumer's image up in the registry; it hashes the build
  job's hash through `after`. The setup job's last step before continuing, `cigen plan --circleci-fill-images`
  (`src/commands/plan_circleci/images.rs`), fills each tag in from the hash files and `.command-outputs/`, writing
  `CIGEN_IMAGE` for the build job, planned config or not, and fails the setup job when a tag can't be filled in. Under a
  sparse planner checkout the tag's command inputs need `reads:` (see command inputs). Two build jobs that push one
  reference without `{hash}` are an error, unless they're in different workflows and the same build
  (`built_images/same_build.rs`, #868: the serialized job plus the loader's fields that change what it runs, without
  its id, workflow and provenance, and the jobs its `needs`, `after`, `after_all_added` and `built_by` name, compared
  recursively, from a snapshot taken before `resolve` writes the template into `env`;
  `tests/built_images_across_workflows.rs`), and a job on another architecture than its build job's gets a warning
  (`built_image_other_arch`). `expand_instances` points `CIGEN_IMAGE_BUILT_BY` at the build job's generated name
  (`images/base` runs as `base`, `tests/circleci_built_images_layout.rs`). `tests/circleci_built_images.rs` runs it in mockci (whose job reports now carry
  the CircleCI image): a parent image's change reruns both builds and the consumer in the new image, an unrelated
  change skips all three, and a failed tag command fails the setup job.
- **A job's image login** (`image: { name | built_by, credentials }`, unreleased): `built_images::take` reads the
  mapping (`name` or `built_by`, and `credentials`, parsed by the services module's parser) and leaves the job its
  image as a string; `Job::image_credentials` is skipped in serialization, so the hash never reads it.
  `check_credentials` checks the password per provider (a secret's name) and, on GitHub, that the image is a container.
  The proto's `ImageCredentials` carries it: CircleCI's `auth` on the job's first image (which the plan's tag fill
  leaves in place), GitHub's container `credentials` (an error beside `github: { container: { credentials } }`).
  `tests/image_credentials.rs`.
- **Restored needs** (`src/orchestrator/after_checks/restores.rs`): `restored_needs` gives the needs
  (not `after`) with `artifacts:` that a job could restore in place of running them: neither it nor any job downstream
  of it takes anything else from them (a `needs` read, a download, a cache a need or a job upstream of it saves, a
  workspace), read with the same `reasons` as an `after` edge. The candidates are checked as a set, every candidate's
  edge read as order-only in `producers` at once, dropping failures until none fail, so a job upstream of two restored
  needs that only they keep running counts as skipping with both. `src/orchestrator/workflow.rs` sends the result as
  `JobDefinition.restores`; `cigen plan --github-decide` takes `--restores JOB=NEED` (each also a `--needs` edge; with
  `--github-hashes` it's an error) and lets such a need skip while its dependent runs, with the
  reason "`job` restores its `artifacts:` from that pass" (`plan_github/decide.rs`). `--circleci-continue` takes it
  too (each also a `requires` edge) and plans it as an `after` edge (`plan_circleci/continuation.rs`, unreleased, on
  main); CircleCI's setup job passes it for each job's received producers (`outputs::received`, known problem 17), and
  the plan fills the job's restore (`plan_circleci/restores.rs`). The GitHub planner passes it
  for each job's `restored` producers (`planner/restore.rs`: only those it generates the restore steps for, see
  known problem 17).
- **A workflow's runner** (`runs_on`, `src/schema/default_runner.rs`): the GitHub runner of each job that names none
  of its own, in place of `ubuntu-latest`. A job names one with a `runs-on` in its `github:` block, or a runner label
  or an expression it wrote as its `image:`; the loader records whether `image:` was written (`Job::image_written`),
  since a job without one holds `ubuntu-latest` there. A container image stays the job's container, on that runner.
  The core sends it in `JobDefinition.default_runs_on` (field 26), which the provider's `determine_runner`, core
  `planning::runner_platforms` and replay read. The hash covers the workflow's settings without `runs_on`, and the
  runner apart, only in the jobs that take it (`tests/workflow_default_runner.rs`). A cigen `matrix:` instance keeps
  its job's `image_written` (`orchestrator/matrix.rs`). `src/config/workflow_runner.rs` refuses one that looks like a
  container image, a macOS or Windows one that a container job takes (GitHub runs containers only on Linux), or one
  without the GitHub provider (`invalid_workflow_runner`); with CircleCI too, `cigen generate` warns that CircleCI
  ignores it (`circleci_runs_on`).
- **Config loading** (`src/config/`, `src/schema/`): one schema in two layouts. `cigen.yml` is the whole document;
  `.cigen/` is the same document split into files (`config.yml` and `config/*.yml` for the top level,
  `commands/<name>.yml`, `templates/<name>.yml`, `workflows/<name>.yml` or `workflows/<name>/config.yml` for a
  workflow's settings, and
  `workflows/<name>/jobs/**/*.yml` for its jobs, where nested directories make ids like `build/compile`). Having both
  layouts is an error (a `.cigen/` holding only CI state such as `bin/` or `cache/` isn't a layout), and so is a key
  defined in two files. Both layouts load to the same config and hash the same.
  - Starlark (#648): the evaluator is `cigen-starlark` (`crates/cigen-starlark/`, outside the workspace with its own
    Cargo.lock, because starlark 0.14.3 turns on serde_json's `arbitrary_precision`, which
    `tests/serde_json_features.rs` guards against). cigen's client (`src/config/starlark/`) starts it only when a
    top-level `.cigen/*.star` exists, and speaks protocol 1 (JSON lines on stdio): `hello` (protocol and version,
    refused unless both match), `evaluate`, then the evaluator's requests (`read_star`, `repo_read`, `repo_exists`,
    `repo_glob`, `yaml_decode`), answered by cigen, and `done` or `failed`. The evaluator has no filesystem access
    (its `.clippy.toml` disallows `std::fs` and friends). Starlark 0.14.3, Standard dialect plus top-level
    statements, f-strings and keyword-only arguments; `json` and `print`, which goes to stderr. Registrations join
    the same `Document` after the YAML files (`layout::insert_registration`, `insert_from_code`): a job, command,
    template or service (`cigen.service`, `services.<name>`, #951) must not exist yet (`defined_twice`, never merged), a workflow's keys merge with its YAML's under the
    usual one-place rule, and each registered key records its `.star` line, which `error_at`, `lower::locate` and
    `cigen explain` (`config::built_by`) report. Only an entry's evaluation registers; a loaded file's top level
    can't. Nothing reads back what's registered. `load()`: `//` from `.cigen/` or relative, inside `.cigen/`, no
    link, `.star` only, evaluated once and frozen, cycles named. `repo.*` (`src/config/starlark/repo.rs`) sees tracked
    files only (`tree::entry`, `tree::read`, `pathspec::list_tracked`), so a sparse checkout reads left-out files from
    git; leaving the project, absolute paths and tracked links are refused. `yaml.decode` uses the loader's
    `parse_yaml`. Values: dicts (string keys), lists, tuples, strings, ints, bools, `None`; floats and anything else
    refused at their key path. Limits: call stack 200, 1,000,000 ticks per file (a thousand helper-built jobs take
    about 9,000), 128 MiB of starlark heap per file (they hold under 1 MiB), and a 256 MiB ceiling on the process,
    which the evaluator's allocator holds (`memory.rs`): a step past it answers `failed` and exits, never aborts.
    Evaluation runs on a 1 GiB stack, so a value nested as deep as the ticks allow prints without overflowing, and a
    panic answers `failed` too (#656). A run costs about 5 ms for one job and 17 ms for a thousand, spawn included.
    Errors: `starlark_error` at the file and line, with the Starlark call stack (`tests/starlark_evaluator.rs`,
    `tests/starlark_config.rs`, `tests/starlark_hash.rs`, `tests/starlark_services.rs` (a service whose image a
    version file gives reaches both providers, and a change to the file moves only the jobs naming it), and `circleci_sparse_setup.rs` for a sparse setup job).
    `explain` names the `.star` line that built a job and lists the files and patterns the `.star` files read.
  - Job templates (`templates:`, `src/config/templates.rs`): a job's `extends` (one name or a list) merges them, in
    order, and then the job's own settings, before the job is read (`templates/merge.rs`), so it's checked, hashed and
    generated as merged and a template's change reruns exactly the jobs that extend it. `env`, `github`, `circleci`
    and `checkout` merge by key; `image`, `runner_platform`, `always_run` and `skip` are replaced; `inputs`,
    `services` and `after` are joined (a null or empty map or list adds nothing, so it keeps the templates' entries;
    `inputs` written as `{ include, exclude }` on either side joins as that form, the includes and the excludes each in
    order, `join_inputs`, #436, `tests/job_templates_inputs.rs`; each exclude a template adds is recorded as a
    `inputs.exclude` origin, and `validate` warns when one removes a file the job's own include, or a group it lists,
    names, `template_exclude_removes_job_input`, #449, `config/template_excludes.rs`,
    `tests/validate_template_excludes.rs`);
    `modules` and `artifacts` may be set in one place only. A template with
    `needs`, `matrix`, `steps`, `run_if_flag` or `extends` (one level only), an empty one, an unknown key, a value a job couldn't
    take, and an `extends` naming an undefined template, none, or one twice are `invalid_template` errors; a template
    no job extends is an `unused_template` warning. An entry left empty in a job's or a template's `github`,
    `circleci` or `checkout`, and an empty `image`, `runner_platform`, `always_run` or `skip` in a template or a job
    with `extends`, is an error (`invalid_value` in a job, `invalid_template` in a template; `templates/empty.rs`,
    reported with the job's other errors), so a job can't clear a template's setting; the schemas refuse the same
    nulls (`schema/passed_on.rs`, and the template's scalars aren't nullable). An `extends` naming an undefined
    template suggests where to define it: the top-level `templates:` of a single file, whatever its name, or
    `templates/` in the directory a split config was read from (`Document::directory`), and one naming a template
    with errors says so (`templates/extended.rs`).
    An undefined service or input group a template added is reported
    at the template (`schema::added_by`). `Job.template_origins` records each setting a template touched,
    its source and the value it replaced, which `cigen explain` shows (`JobHash.templates`). The `extends` names
    themselves aren't hashed.
  - The top level, workflow settings and jobs are strict: an unknown key is an error that names its file and path and
    says what to write instead (a close match, a renamed key such as `requires` → `needs`, or a provider-only key
    to move into a `github:` or `circleci:` block). Module parameters are strict too. Commands still accept unknown keys.
  - Steps keep every key they're given. Keys cigen doesn't model (`id`, `shell`, `continue-on-error`, CircleCI's
    `when`) are hashed and passed to the provider untouched; a key can sit beside `run:` or inside it. The GitHub
    provider fails on a key a GitHub step can't have, naming the job and step. A step whose `run:` is a command or a
    mapping is always read as a run step (`src/schema/step_parse.rs`), so a mistake in it is an error, not a step
    passed through unchecked.
  - Job and step `env` values are text, numbers or booleans (`RUST_BACKTRACE: 1`), each passed on as text
    (`src/schema/env.rs`); a list, a mapping or an empty value is an error naming the key (`env.NAME`).
  - Errors are data (`src/config/error.rs`): file, line (for YAML syntax errors), key path, message and suggestion.
    The top level is checked first; then each command, workflow and job on its own, so one bad job doesn't hide the
    problems in the others; then `needs` and input groups across the jobs that parsed. Every unknown key in a part is
    reported, in document order (`src/config/parse.rs` takes each one out and parses the rest again, since serde stops
    at the first; issue #61), and unknown top-level keys don't stop the rest being checked. A file that can't be read
    or parsed as YAML stops loading at that file.
  - A config must name its provider (`provider: github`, `provider: circleci`, or a list).
  - Keys: `needs`, `inputs` (globs and `@group` references), top-level `input_groups` (groups may include other
    groups; cycles and unknown groups are errors; a `\` that doesn't escape a glob metacharacter, a `\\`, and a
    glob with a `\` that matches no files are errors, `pathspec::check_separators` and `check_matched` (also checked when
    the config loads, `config/input_matches.rs`), as `docs\guide` or `src\*.rs` would match nothing; a glob starting with `!` is an error too, since gitignore reads it as an exclude (`pathspec::check_exclude`, in inputs, input groups, `unclaimed` and every hashed pattern, `tests/exclude_patterns.rs`); a job's `inputs` or an input group may be `{ include, exclude }` (#346, `schema::InputList`): a list's files are its includes' minus its excludes', an exclude applies to everything its list declares (a group's only to the group, a job's to its groups too, `config::input_group_globs`), it removes files only from declared globs, never derived inputs, and drops a submodule's pin only when it covers the submodule's path (`hashing::patterns::hash_excluding`, which is `hash` unchanged with no exclude); the list form serializes as before, so `[a]` and `{ include: [a] }` hash alike; explain shows each exclude, where it was written and what it removed, and marks derived files inside one as kept; `validate` and `generate` warn about excludes that remove nothing (saying so when one matches only ignoring case), remove everything, or cover a derived file (`hashing::excludes`; each exclude is credited with every file it covers, so a job's exclude overlapping its group's isn't called a typo); the mapping's mistakes are errors that name the key or value and where it is (config errors carry the full key path, `config::parse` with `serde_path_to_error`; `tests/input_excludes.rs`, `tests/input_excludes_report.rs`, `tests/input_excludes_errors.rs`, `tests/input_excludes_warnings.rs`); a `!` outside inputs (`unclaimed`, `hash --pattern`) says a glob there can't exclude, and only inputs' error suggests the mapping (`pathspec::check_input_pattern`); a job's input glob that matches no files but matches some ignoring case that none of the job's other inputs match exactly is an error naming git's spelling (a submodule's path counts as a file, `gitlinks::reaches_inside_ignoring_case`), when the config loads (`pathspec::CaseCheck`: a fresh listing each time the config loads, which generating then reuses (`CaseCheck::relist` and `shared`, so `cigen replay` checks each commit against its own tree, `tests/case_inputs_replay.rs`), every pattern matched in one pass of a combined glob set, split in halves when the set is too big to build (globset's size limit) so no pattern goes unchecked, and a single glob too big even alone is an error naming it (its first 80 characters and its length), the case-ignoring pass only for patterns that matched nothing (`pathspec/case/matching.rs`); each refused glob is its own error; tracked files, or outside git every file on disk for the error, as hashing reads them, and the files `.gitignore` doesn't ignore for the warnings; per job, and per input group no job uses; escaped globs count towards what the job hashes, as in `hash`; every refused glob of a job is named; a file named in a collision warning isn't named again as a partial match; `\!` has its own error, showing the glob to write (`pathspec/bang.rs`), `tests/case_inputs_followups.rs`) and when `cigen hash` hashes a job with an input that matched nothing (the same check over that job's inputs; `hash` loads the config without checking every job, `config::load_for_hashing`; patterns cigen adds aren't checked), as Windows and macOS would open the file the input doesn't hash (#301, `tests/case_inputs.rs`, `tests/case_inputs_siblings.rs`); case is ASCII-only, as git's `icase` is; `cigen generate` warns about tracked files that differ only in case where an input matches one, `inputs_differ_only_in_case`, and about an input matching files only ignoring case that no input of the job hashes, `input_matches_more_ignoring_case`), `services` (a job's `services:` must name a top-level service,
    checked before modules expand, with a hint when another job's module adds that name), `commands`,
    `workflows.<name>.jobs`, a job's `modules`. `packages` is an error that says to use `modules`.
  - Provider blocks are passed through unchanged: a job's `github:` or `circleci:` block becomes that provider's job
    extras, a workflow's becomes its workflow settings (`on`, `permissions`, `concurrency`), and the top-level block
    goes into the provider's raw config.
  - Job ids are unique across workflows. In a nested job, `needs: [compile]` names a sibling (`build/compile`) when one
    exists. With `stage_prefix` on, a job needs the instances of a job in its own stage when there are any, and every
    instance in the other stages otherwise. A `needs` or `after` entry may also name one instance of a matrix job
    (`build-amd64`), and a matrix job's entry may read its own matrix (`build-${{ matrix.arch }}`), so each instance
    waits for its pair (`src/schema/needs.rs` checks each instance's name, cleaned as instance names are, and that
    `after` doesn't name an instance the paired needs wait for; the DAG resolves it). A job id that's also another job's
    instance name is refused, since `hashed_needs` hands the hasher bare names. A job's hash folds in
    only the instances it waits for when that isn't all of them (`orchestrator::hashed_needs`, one instance hashed by
    `hashing::matrix::instance_digest`), and the whole job otherwise, as before. A hash step's view of the config,
    where one instance replaces its matrix job, keeps the job's definition (`Job::matrix_source`), so the other jobs'
    needs on its instances still resolve.
- **JSON schemas** (`schemas/v1/`, generated from `src/schema/` by `src/schema/json.rs`): `cigen.schema.json` for a whole
  `cigen.yml` (and `.cigen/config.yml`, `.cigen/config/*.yml`), and `workflow`, `job` and `command` schemas for the
  other files of a `.cigen/` directory. They are as strict as the loader: unknown keys are errors except inside
  provider blocks, commands and steps; a job's `modules` list the registered modules and their parameters; only the
  top level allows `$schema`. `tests/json_schema.rs`
  fails when they're stale (refresh with `CIGEN_UPDATE_GOLDEN=1 cargo test --test json_schema`) and checks every
  config in the repository against them.
- **Derived inputs** (`src/inputs.rs`, `src/hashing/needs.rs`): `cigen hash --job` adds, on top of a job's
  `inputs`, the hashes of the jobs it `needs` as generated (transitively, so a changed build reruns the tests that need
  it; a stage's `needs` included, from the job graph, `src/orchestrator/needs.rs`), the
  commands it uses (through other commands too), the services it names (one it can't find is an error), the top-level provider blocks, every project
  file its steps name (`sh scripts/check.sh`, `require('./x.js')`, every file and link of a local `uses: ./action` or `uses: $/action` (both from the repository root; `./src/x` under a checkout's `path: src` is the project's `x`, `src/inputs/checkout_path.rs`, `tests/local_action_checkout_path.rs`) and what its action.yml names in turn, nested local actions included, `src/inputs/named.rs`; an action with a link out of the repository or a dangling one, a JavaScript or Docker action's file outside its directory, or a path built from the action path in any way but a literal one (another spelling, `..`, `dirname`/`realpath`/`readlink`, a `%`/`#` expansion, an input, a variable in the same word; `src/inputs/named/action.rs`) is unhashable, while paths computed at run time without the action path aren't followed (known problem 41); a `uses:` cigen can't place, such as a missing directory, a path out of the project or an unknown form, makes the job unhashable: `src/inputs/named.rs`), and the root
  every file of a Docker build's context and its Dockerfile (`docker build`, `docker buildx build`, `docker image
build`, `docker builder build` or `podman` anywhere in a script's command, from each directory the step may be in,
  and `docker/build-push-action`'s `context` and `file` from the workspace, none meaning the whole project;
  `.dockerignore` isn't read, a Dockerfile's own `<Dockerfile>.dockerignore` is hashed; `docker buildx bake`,
  a named context that isn't a project folder, a context or Dockerfile cigen can't place or that isn't in the
  project, and a build it can't parse make the job unhashable: `src/inputs/steps/docker.rs`, #546; a quoted variable
  in a tag, build argument and the like is allowed by the strict reader, `strict/programs.rs`, #552), every file under
  a project folder or file a container is given (`docker|podman run|create` or `container run|create` with `-v` or
  `--volume` before the image, inside a command substitution too, `steps/docker/substitutions.rs`, which builds read as
  well; sources rooted with the step's rules, so CircleCI's working directory counts; named and anonymous volumes, tmpfs
  and the runner's and system's folders are left out; a source cigen can't place, `--volumes-from`, one that climbs
  out of the project (with `..` from outside it too, or through a committed link), or one that may hold the
  checkout (`/`, a home folder, a `work` or `_work` folder, a Windows drive, and on CircleCI a folder holding the
  working directory or any other home or absolute folder: `mounts/place.rs`) makes the job unhashable; `$( )` and
  backticks are read with their quotes and backslashes, in `paths/shell.rs` too:
  `src/inputs/steps/docker/mounts.rs`, #619); the image of each container a step starts (`docker run|create`,
  `container run|create`, `podman`, `nerdctl`, in `$( )` and `sh -c` too) is hashed by the digest its registry gives
  now, through the job images' `images::pin` (`src/inputs/steps/docker/runs.rs`, `Walk::images`, #807): the image is the
  first word after options cigen knows (`RUN_FLAGS`, `RUN_VALUES`, `SHORT_FLAGS`, `SHORT_VALUES`), and an option it
  doesn't know, or a reference with an expansion, makes the job unhashable (refused under strict); pull, tag and push
  alone aren't hashed, and an image a `docker build` earlier in the same job tags (`-t`, `--tag`, compared through
  `ImageRef`, in script order: `Walk::built_images`) isn't looked up, as the build's inputs cover it, when the build
  surely ran first (`runs::Order`: top level, first in its list, ending it under errexit or straight before the run
  with `&&`, in a step with no `if:`, `continue-on-error` or `when:`, counted in `Walk::conditional`); a run of a
  name `docker tag` (or `image tag`) gave is hashed as a run of its source, by the same rule (`docker/tags.rs`,
  `Walk::tags`, #831: a sure tag replaces the name, one that may not have run adds its source beside it, a tag in
  `$( )` or `sh -c` is one that may not have run, chains follow through, and a later build or tag of the name replaces
  it) (`tests/step_image_digests.rs`); a run whose image is written in the same words as a tag a surely-run build in
  the same script gave, holding plain `$NAME`/`${NAME}` expansions cigen can't see, runs that build's output too, while
  the run stands at the top level, or straight after the build's `&&` in its shell (not in `( )`, `$( )` or a
  pipeline stage), no command between them names one of those variables other than as an expansion (`runs::unseen_tag_holds`) and the
  step sets no variable its text doesn't show (`may_set_variables`); the strict grammar takes any quoted word as a
  run's image and leaves it to this reader (`strict/proven.rs` `image_reference`, #933,
  `tests/docker_run_after_build.rs`); each image a step's Docker build pulls (`FROM`, `COPY --from`, `RUN --mount`
  `from=`, read by `docker/dockerfile.rs` after joining continued lines and leaving out comments and heredoc bodies;
  an earlier stage's name, a stage number and `scratch` aren't looked up; a variable reads a global `ARG` from the
  build's literal `--build-arg` or the `ARG`'s literal default, and anything else is unhashable, as is a Dockerfile
  from standard input; the `# syntax=` frontend counts, a `BUILDKIT_SYNTAX` build arg is unhashable; a named context
  (`--build-context`, `build-contexts`, `additional_contexts`, in `dockerfile::BuildArgs`) replaces its name, a
  `docker-image://` one looked up, a project folder from `--build-context` or `build-contexts` hashed by
  `docker/named_contexts.rs` (#835: only the paths a `COPY`/`ADD --from=<name>` copies, with the folder's
  `.dockerignore`, when `dockerfile::copied_from` places every raw-text mention of the name and no copied path is or
  holds a link; otherwise the whole folder) and any other kind unhashable, and `writers/unlisted.rs` doesn't read an image
  context as a download) and each compose service's `image:` (unless `pull_policy`, the last of every file the
  command merges, is `build` or `never`, since compose pulls before it builds) and its `build:`'s Dockerfile
  (`compose/services.rs::images`, over all the command's files at once) are pinned the same way (#808,
  `tests/build_image_digests.rs`); a build follows `docker tag` names as a run does, a tag in its own script as one that
  may have run (`Walk::step_tags`); a reference made of the job's named command inputs (`"ci:${BASE_TAG}"`, #806)
  counts as seen while nothing in the job sets the name again (job env, an earlier step's raw text naming an
  environment file, the step's raw text holding the name other than expanded): the walk marks it
  (`docker/command_values.rs`), the strict reader accepts it in a run's image position and as a `--build-arg` value (`strict/proven.rs`; the walk
  marks build-arg values only, which a `FROM` reads through `dockerfile::expand`), and the
  hash resolves the job's command inputs before deriving and fills it in (`ImageContext::commands`,
  `images::fill_in_commands`); `pull`, `push`, `tag` and `manifest inspect` accept any double-quoted reference
  (`docker/moving.rs`: known options only, the reference count checked), and a pull or tag by a reference cigen can't
  see makes the job unhashable unless everything after it is harmless (`docker/later_use.rs`, `Walk::unseen_pull`, an
  allowlist: a moving command by its own name or a literal `echo`, `printf`, `true` or `:`, in the rest of the step,
  its `$( )` and `sh -c` text, and every later step, which must be a bash or sh run step whose raw text has no
  substitution, here-document or `&`; a `uses:`, module, command or `background:` step is a use, and so is a
  background process, or an earlier action with a post step other than checkout's and cache's (their names in any
  case, #475),
  `Walk::left_running`; `later_step` records in the step's origin and `trust_inputs` is a run step's key, so a trusted
  later step's `trust_inputs` covers its use, #857); a step that may set variables unseen (`.`, `source`, `eval`, `exec`, a function, `set -a`,
  a builtin given a computed name: `command_values::may_set_variables`) leaves no command input seen
  (`tests/unseen_image_pulls.rs`), the same for a compose command's services (`docker compose
  run|up|create|watch|build`, `docker-compose`, `podman compose`, `podman-compose`, `nerdctl compose`, inside `sh -c`
  and `$( )` too: the compose file and its override, which become inputs, and every bind-mount source (short syntax
  split as `-v` is, so a drive's colon stays in the source), build context, Dockerfile, `env_file`, `configs` or
  `secrets` file and local-driver volume's `device` (`type: none`, or `bind` or `rbind` in `o`) they name, merge keys applied, from the compose project's folder; `run`'s own `-v`,
  `--volume` and `--mount`; `.env` where it runs and in the project folder and each `--env-file` (else each `COMPOSE_ENV_FILES` file), hashed
  whole; the
  compose file found from each folder the step may be in, only none found anywhere refused; `COMPOSE_FILE`,
  `COMPOSE_ENV_FILES` and `COMPOSE_PATH_SEPARATOR` read from a literal in the step's `env:` (or `environment:`) or the
  job's environment, every source its providers merge into it, CircleCI's `circleci: { environment }`, its first docker
  image's and its executor's included (an executor cigen can't find, such as an orb's, may set any of them; a `<< >>`
  parameter is no literal) (`steps/job_env.rs`, which the checks of what any `env:` sets read too; `compose/env.rs`). An `-f` cigen can't place,
  `--project-directory`, one of those variables anywhere else (a run text naming it, as a `$GITHUB_ENV` write would,
  an env file setting it, a value with a variable, providers that disagree, an environment an unread step may have
  set), `include`, `extends`, a remote context, a variable
  in a path or in a volume's driver, `type` or `o` makes the job unhashable: `steps/docker/compose.rs`, #632), and for the other routes into a container
  (`steps/docker/routes.rs`, #636): a job's GitHub `container:` and `services:` and the top-level services it names
  (`volumes`, and `-v`, `--volume` or `--mount` in `options`), a `docker://` action's `args` and `entrypoint` naming
  `/github/workspace`, `docker cp` of a project path (or of the file `docker cp -`'s input is redirected from) into a
  container, `nerdctl run|create|cp|compose`, each tool's global options read from its reference
  (`steps/docker/globals.rs`; one cigen doesn't know before `run`, `create`, `cp`, `compose` or a build makes the job
  unhashable), and the command a shell is given with `-c`, past its options (`-o name`, clusters such as `-euxo
  pipefail`, `--rcfile`, `--`),
  every action and its `with:` inputs read as GitHub reads them, the
  owner, repository and input names in any case (`Docker/Build-Push-Action` with `Build-Contexts:`;
  `src/action_inputs.rs`, used by every reader of a step's action or inputs: the docker action, `pnpm/action-setup`,
  cache and artifact restores, uploads, checkout options and the untrusted-checkout warning, download checks,
  toolchain narrowing and the after-checks scan; one input set twice in two cases makes the job unhashable where it
  matters, #668; mockci matches actions and inputs the same way),
  toolchain pins (also each one in a directory a step is placed in or a script's `cd` reaches, or between it and the
  root, `inputs/dir_pins.rs`, `tests/working_directory_pins.rs`, #701; `mise.local.toml`, `.mise.local.toml` and
  `mise.lock` too, #569, the lock hashed whole even in a narrowed job; each mise config's `[env]` `_.file`, `_.source`
  and `_.path` targets, placed from the config's directory or `{{config_root}}`, a `_.file` or `_.source` cigen can't
  place making the hash a value used once, and a `_.path` outside the project left out as the machine's, `inputs/mise_env.rs`, `tests/mise_env_files.rs`;
  every other config mise reads in the root and in each of those directories, hashed whole: `.miserc.toml`, every
  environment's `mise.<env>.toml` (`MISE_ENV` isn't resolved), `.config/mise/`, `.config/mise.toml`, `mise/`,
  `.mise/` and their `conf.d/`, with a mise monorepo task's `//dir:task` directory counted as a step's and `//...`
  counting every mise config, `mise -C dir`/`--cd dir` adding `dir` from the root and from each step directory (a
  glob, variable, `~`, absolute or climbing `dir` counting every config), and the five `MISE_CONFIG_FILE`-like
  settings (job or step `env:`, or `NAME=<literal>` in a step's text) adding the configs they name in the project, any
  other value or mention making the hash a value used once (#934 review), `inputs/mise_configs.rs`,
  `tests/mise_config_locations.rs`), lockfiles and `package.json` `packageManager`, every tracked `package.json` (its
  scripts are what `npm run` runs; `src/inputs/packages.rs`), plus each module's resolved parameters, its steps for
  every provider the config names, and the files it contributes. Each rule includes too much rather than too little.
  Files Rust compiles in (#554, `inputs/compiled_in.rs`, `hashing/hasher/compiled_in.rs`): after the declared inputs,
  each tracked `.rs` file among the job's hashed files is read once per run and scanned for `include_str!`,
  `include_bytes!` and `include!` with a literal path (from the source's directory) or
  `concat!(env!("CARGO_MANIFEST_DIR"), "/…")` (from the nearest `Cargo.toml` above it); each target the job doesn't hash
  already, and that's a file the checkout has, is hashed as `\0compiled-in\0` and listed with its source (`by`), so a
  job whose includes stay inside its inputs hashes as before. An `include!` target of any name (`Include::Source`) is
  scanned too, from its own directory and with each including crate's manifest (keyed on the file and the crate),
  until nothing new turns up; an `include_str!` or `include_bytes!` target is never scanned (#562 review). A target
  outside the project makes the hash a value used once; a macro in a comment or a string literal
  (`compiled_in/code.rs`, so a test holding source text adds nothing), another macro's argument (`OUT_DIR`) and an
  untracked target add nothing (`tests/rust_compiled_in.rs`).
  Files Ruby and shell scripts load (#631, `inputs/loaded.rs`, `hashing/hasher/loaded.rs`, called from
  `hasher/beyond.rs` after compiled-in files): the scripts a step names and the files `inputs` name singly (a literal
  pattern matching one file; never every file under a glob, which cost Discourse 2-3x per hash and a sparse Mastodon
  clone 3,400 blobs in round 1), when `.rb`, `.rake`, `.sh`, `.bash` or extensionless with a ruby or shell `#!`, are
  read for `require_relative`, `require` of `./`/`../`, `load` and `autoload` with a literal or a path from the file's
  place (`File.expand_path`, `File.join`, `+` and `#{}` of `__dir__` or `File.dirname(__FILE__)`), and for `.` and
  `source` of a literal path or one from the script's directory (`dirname "$0"`, `${0%/*}`, `BASH_SOURCE`, `realpath`
  and `readlink -f` of `$0`, `cd … && pwd`, `realpath`, or a variable assigned one of those), then followed
  recursively with `$0` held as the entry script's directory. Working-directory paths count from the root and every
  directory down to the script's. A `../` path is hashed when it stays inside the repository; absolute and `$VAR`
  paths add nothing; a `require_relative` cigen can't read makes the hash a value used once, and a name is a call
  only when `ruby::opens_a_call` holds for what follows it (#789: a regex's `\s` isn't). Link loops are bounded
  (`tree::is_file` and `tree::read` stop at `MAX_LINKS`) (`tests/script_loads.rs`, `tests/script_loads_skip.rs`).
  A job with `toolchains: [..]` hashes only the root pins and lockfiles of its toolchain families
  (`src/inputs/families.rs`, `src/inputs/narrow.rs`). A template's `toolchains` is replaced like `image`, and a
  workflow's goes to each job with none after its templates (`config::lower`, `Job.toolchains_from`, #821); `explain`
  names where it came from, and `cigen validate` refuses an inherited list that leaves out a family `narrow::scan`
  finds in the YAML of one of the job's steps or a step of a command it calls (`unlisted_toolchain`,
  `config/narrow.rs`, `tests/toolchains_inherited.rs`). `toolchains: none` (unreleased, on main; held as the one word
  `none`, `Job::no_toolchains`) hashes no family's root files (`narrow::choose_none`); `cigen validate` refuses it,
  wherever it came from, for each family a module or `narrow::scan` of a step names unless the job's own `inputs`
  name one of that family's pins by path (`narrow::pin_listed`: `/rust-toolchain.toml`, not a glob, and no exclude matching it as a glob, `pathspec::matches`),
  naming the family, the word and the pins to list (`config::narrow::none_used`). A family only a script or package
  script names (which validate doesn't read) is still hashed, not dropped. `[]`, `[none]` and a bare word other than
  `none` are refused, `[]` pointing to `none` (`tests/toolchains_none.rs`). The hashed families are the listed ones, its modules', and every family whose command
  stands as a word in its steps, the scripts and local actions they name and the root `package.json` scripts it runs
  (a word match that only adds); `.tool-versions` and mise files count in every job, a narrowed one hashing each
  as a derived config entry without the pins of other families' core toolchains (#555, `src/inputs/shared_pins.rs`:
  `node`, `nodejs`, `golang` and the like in any backend's spelling, `asdf:`, `vfox:` and `aqua:` included; packages,
  other tools and the rest of a mise file stay, a file that isn't TOML whole, a package's runtime stays while any shared
  pin holds a package of its backend (`npm:` for `node`), and a job whose texts name `mise` keeps every pin), and every
  `package.json` and `packageManager` follow the node family. The list is the user's statement and cigen doesn't check
  it: a script, hook, alias or tool that starts another toolchain's tool unseen makes the job skip when that lockfile
  changes, which the docs say first. Without the key a job hashes every family's files and its hash is unchanged; the
  list is sorted before hashing, so reordering it doesn't rerun the job, and a template can't hold it. There is no
  top-level default: one that inferred the families from the job's commands was tried in #348 and dropped (see
  DIRECTION.md). `cigen explain` lists each family with its reason (`tests/narrow_inputs.rs`,
  `tests/narrow_inputs_reports.rs`).
  A module's floating pins (`Module::floating`) are resolved at hash time (`src/hashing/floating/`), so a new release
  reruns the job. The `rust` module's `stable`, `beta`, `nightly` or `X.Y` (from `toolchain:` or the toolchain file):
  `cigen hash` and `cigen explain` fetch the channel's current `channel-rust-<channel>.toml.sha256` from
  `CIGEN_RUST_DIST_URL` (default `https://static.rust-lang.org`; 5s timeout, once per channel per process) and hash it.
  The `node` module's loose version on GitHub (`22`, `22.11`, `lts/*`, `lts/jod`, `node`, an npm range such as
  `engines.node`'s `>=20 <23`; `src/hashing/floating/node/mod.rs`): they fetch `index.json` from `CIGEN_NODE_DIST_URL`
  (default `https://nodejs.org/dist`; 5s timeout, once per process) and hash the newest release, prereleases left out,
  that the version takes in (`v22.12.0`); a version no release satisfies warns and runs, as a failed fetch does. On
  GitHub an exact version is a pin too, resolving to itself, and the hash step writes each module's release as
  `node_release_<digest of the module's path>`. setup-node's `node-version` reads it (the version as written, with
  `check-latest: true` for a loose one, when it's empty or the job has no hash step; `node-version-file` only when
  it's empty, and a version file always gets `check-latest`), so a version changed without regenerating still installs
  the release the hash names. The planner writes each planned job's releases as
  `node_releases_<job>`, and the job's hash step takes them (`cigen hash --node-releases`), so a planned job hashes and
  installs the release its plan hashed. Node's go as tags (`v22.12.0`), and Python's, uv's, Go's, Temurin's and cargo
  tools' (`python:3.12`) as hashed (`src/commands/plan_github/outputs.rs`): until the fix they went as tags too, and a
  Python job hashed `v3.12.8` where its plan hashed `3.12.8`, so it never skipped. A version cigen can't read (`lts/-1`, `stable`) fails generation and the hash. A
  failed fetch warns and hashes a value used once, so the job runs. Exact versions (`1.80.1`, `nightly-2026-12-01`,
  `22.11.0`) aren't fetched. On CircleCI Node comes from the image, whose exact tag is hashed already, so Node isn't
  resolved there.
  The `rust` module's `tools:` (#804, `src/hashing/floating/cargo_tool.rs`, `src/modules/rust/tools.rs`): each tool is
  a pin (`cargo_tool`, the tool as written). An exact `tool@1.2.3` resolves to itself and is installed as written; a
  bare tool or a line (`tool@0.6`) resolves to the newest stable release it takes in, from install-action's
  `manifests/<tool>.json` at the pinned install-action commit (`CIGEN_CARGO_TOOL_MANIFESTS_URL`), or, when there's no
  manifest (a 404), from the crates.io sparse index (`CIGEN_CRATES_INDEX_URL`), yanked releases left out. The hash
  step writes it as `cargo_tool_release_<digest of path and tool name>`, and the install-action step's `tool:` reads
  it, the tool as written when it's empty. A tool neither list has, or a failed fetch, warns and runs. CircleCI refuses
  `tools:`; replay hashes tools by name (no release dates). A job without `tools:` hashes as before.
  The `rust` module's `toolchain: msrv` (#805, `src/modules/rust/msrv.rs`, `src/hashing/floating/msrv.rs`): `rust-version`
  from `[package]` in `path`'s `Cargo.toml`, or `[workspace.package]` for `rust-version.workspace = true`: from the root `package.workspace`
  names (a directory from the crate's; one outside the project, or with no `[workspace]`, is an error), else from that
  same file when it has a `[workspace]` too (a root package, as loco-rs has), else from the nearest `Cargo.toml`
  above with one (a virtual manifest's own). It's read at load and again by
  `floating`, from the tree being hashed, as a `rust_msrv` pin that resolves to itself (plus the channel pin for a
  `1.75`), written as `rust_msrv_<digest of path>`. With a hash step the install step's script names only
  `"$CIGEN_RUST_MSRV"`, set in its `env:` from that output, so the modules digest doesn't change with `rust-version`
  and no regenerate is needed; without one it installs the version read at generate time, and the job never skips.
  Only `1.75` or `1.75.0` is accepted (the text is a pull request's). A missing value fails the load naming the file.
  CircleCI refuses it: with no hash-step output, it would install the generated version while the hash covered the
  commit's (#805).
  Command inputs (#242, unreleased, on main; `src/schema/inputs/command.rs`, `src/hashing/command/`): an `inputs` or
  input group entry `{ command, name?, timeout?, reads? }` (1 to 60 s, default 5) runs as
  `bash --noprofile --norc -eo pipefail -c` from the project root, stdin closed, once per process per command text and
  timeout (`command::key`, also the hand-off's key), and the hash covers the text, `name`, timeout and the SHA-256 of
  stdout's exact bytes (`hasher/commands.rs`). A non-zero exit, empty output, a timeout (the process group is killed,
  `kill -s KILL -- -<pgid>`), more than 1 MiB (64 KiB for a named one, which travels through GitHub's job outputs), a
  command that can't start, or a named output that isn't UTF-8 without NUL hashes a value used once, with a warning.
  `config/command_inputs.rs` refuses a duplicate `name`, a `name` the job's `env:` sets, and a job on a Windows runner
  (GitHub's platforms or a CircleCI Windows executor); the entry refuses an empty command, `${{`, a CircleCI
  `<< pipeline.*|parameters.*|matrix.* >>`, a bad or `CIGEN_`/`GITHUB_`/`RUNNER_` name, `NODE_OPTIONS` or `CI` (GitHub's
  runner won't set them), a name for which `strict::variable_changes_commands` holds (`PATH`, `BASH_ENV`, `LD_PRELOAD`,
  `CC` and the rest: the output could name an unhashed project file), and unknown keys. `reads:` globs join the
  list's file inputs as it's read (`InputList::push_command`); under `planner: { checkout: sparse }`,
  `config/command_inputs.rs` refuses a command input without `reads` and a `reads` glob with no fixed folder below the
  root, and `command_inputs::planner_reads` (`CigenSchema.planner_reads`) adds each `reads` glob's folder and each
  script path's folder to both providers' sparse sets (`tests/circleci_built_images_sparse.rs`). The plan hands each job what its closure's commands printed
  (`command_outputs_<job>` on GitHub, `.command-outputs/<job>.json` to `CIGEN_COMMAND_OUTPUTS` in the CircleCI
  continuation), as digest, length, the output only for a named input, or the plan's failure; the job hashes that
  without running the command (`JobDefinition.command_inputs`, `Planning::hashes_commands`).
  `cigen hash --export-env github|bash` (`JobDefinition.command_env`) writes each named output less one trailing
  newline, empty on failure, to `$GITHUB_ENV` or `$BASH_ENV`; a job with no skip flow gets no variable. `explain` and
  the plan's step summary show the exit, digest, length and time, never the output; a named output still shows in the
  job's log (the hash step's env header with `CIGEN_COMMAND_OUTPUTS`, and every later step's), in
  `$GITHUB_ENV`/`$BASH_ENV` and in CircleCI's continuation `environment`, escaped there as `\<<`
  (`plan_circleci/channels.rs`). Replay never runs one: `Source::AsOf` gives a value used once unless
  `--assume-fixed-commands`; `Source::Fixed` (and `--no-resolve`, validate, unclaimed) a fixed value.
  `CIGEN_COMMAND_OUTPUTS_FILE` stands in for running them. `orchestrator/command_env.rs` refuses a `name:` on a job with
  no skip flow on a provider (no hash step sets it), in `generate` and `validate`. `cigen validate` warns
  (`command_reads_job_env`, `config/command_inputs/env.rs`, textual `$NAME`/ `${NAME}`) when a planned job's command
  names a variable only its `env:`, `github:` `env:` or `circleci:` `environment:` sets.
- **Checkouts**: efficient by default. On GitHub every checkout is `actions/checkout` at its default depth of one
  commit, with `persist-credentials: false` (`plugins/provider-github/src/setup.rs`); on CircleCI the built-in
  `checkout`, whose `method` defaults to `blobless`. A per-job sparse checkout isn't a default: a job's `inputs` say what
  its hash covers, not every file its steps read. The module caches were reviewed against each tool's docs in
  [MODULE_CACHES.md](MODULE_CACHES.md): no restored cache can change a job's result. The rust module's CircleCI cache
  is pruned (#718). The playwright module's browser cache was measured faster than a download in 29 of 32 GitHub jobs,
  so it stays.
- **Local clone** (`local_clone:`, `src/schema/local_clone.rs`, `src/config/local_clone.rs`,
  `src/local_clone_scripts.rs`, `plugins/provider-github/src/job/local_clone.rs`,
  `plugins/provider-circleci/src/local_clone.rs`): GitHub and CircleCI (#873, unreleased), and a placed form's key,
  replacing the job's (`placed_job`; `check` reads each form's setting too). The scripts are GitHub's,
  in `src/local_clone_scripts.rs`; CircleCI's swap the fragments that name the host (`CIRCLECI_PREPARE_SWAPS`: SSH
  fetches from `$CIRCLE_REPOSITORY_URL` after the provider's SSH preparation, `CIGEN_LOCAL_CLONE_SSH`, and the
  checkout's keyscans, `uname` for the Linux check, a fork's pull
  request (`CIRCLE_PR_REPONAME`) skipping, the working directory, `ERROR:` lines for annotations), each asserted to
  occur once. On CircleCI they're two commands, `cigen_local_clone_prepare` and `cigen_local_clone_verify`, written
  only when a job uses them, around the job's checkout; Prepare's command can't fail the step
  (`tests/local_clone_circleci.rs` runs them with cigen's shallow checkout against real git). On GitHub: on a
  self-hosted Linux runner, "Prepare local clone"
  updates a bare mirror (`<path>/<owner>/<repository>.git`) under `flock -w`, each fetch under `timeout`, and links the
  workspace's `.git` to its objects through `objects/info/alternates`. It skips `pull_request_target` and every event
  about a fork's pull request, runs git with no hooks or `fsmonitor`, rewrites the mirror's config under the lock,
  removes a workspace `.git` whose mirror is gone and an index with skip-worktree or assume-unchanged entries, and
  gives up (`continue-on-error`) on any problem, leaving `actions/checkout` to fetch everything. "Verify checkout" fails the job unless `HEAD` is
  `github.sha` with a clean tree, and, when the workspace borrows objects, re-hashes the commit and every file and
  rebuilds the commit's tree (about 3 s for the Linux kernel on 12 cores). The files are hashed into copies of the
  index's entries without their stat data, so line-ending conversion follows them (`text=auto` over committed CRLF
  files) and every file is hashed; the tree is written from a new index, never one whose cache-tree came from the
  checkout. Verify runs only on self-hosted Linux, and refuses skip-worktree and assume-unchanged entries;
  both steps expect skip-worktree entries only when the job's `checkout:` has `sparse-checkout`
  (`CIGEN_LOCAL_CLONE_SPARSE`), never on the workspace's `core.sparseCheckout`, which an earlier job can leave (with
  `sparse.expectFilesOutsideOfPatterns`, git then keeps the bit on a planted file, and status shows it clean). Both scripts are in the workflow's `env:`,
  never the checkout. Refused (`invalid_local_clone`) for `true`, a relative path, `timeout: 0`, a job whose checkout
  names a `ref` or `repository`, and a `pull_request_target` workflow; a `container:` job or a GitHub-hosted label is
  warned about (`local_clone_unused`). Not in any hash. macOS always skips (no `flock`). `tests/local_clone.rs` runs
  the generated scripts against real git with mirrors behind, ahead, deleted, locked and poisoned.
- **Pinned actions** (#32 part 1, `src/actions/`): every action cigen writes (the checkout, the skip cache's restore and
  save, the planner's lookup and the gate's save, the `cigen-bin` download, and the modules' setup-node, pnpm,
  setup-ruby, rust-cache, kache and `actions/cache` steps) comes from one table, `src/actions/action.yml`, a composite
  action that `build.rs` turns into constants and Dependabot keeps current (`.github/dependabot.yml`, a 7-day
  cooldown). A Dependabot PR fails CI until an agent regenerates the goldens, the explain snapshot and
  cigen's own workflows on its branch (CLAUDE.md); no workflow with write access runs on Dependabot branches. Each is a full commit SHA; the GitHub provider writes its release tag after it as a comment
  (`plugins/provider-github/src/pin_comments.rs`). Checkout v7.0.1, cache v6.1.0, download-artifact v8.0.2 and
  setup-node v7.2.0 run on Node.js 24, so generated workflows need runner 2.327.1 or newer. A job's hash covers the pins
  its generated steps use (`actions::used_by`: the checkout for a config that generates GitHub workflows, and each pin
  a module's expansion names; `src/hashing/hasher/action_pins.rs`), so between two builds of one cigen version a bump
  reruns only those jobs (a release reruns every job anyway: the hash covers cigen's version;
  `hasher/action_pins/tests.rs` bumps a pin through `actions::with_table`); the skip cache and the `cigen-bin`
  download aren't in it. Tag comments go only on step keys, never inside a `run: |` script. `tests/action_pins.rs` fails on a `uses:` in a fixture's workflow that isn't a SHA and isn't in its config.
- **Globs** (`src/pathspec.rs`): every glob cigen hashes (job and group `inputs`, module inputs, `hash --pattern`) is
  matched by `pathspec::list_files`, with gitignore's rules: a glob with no `/` matches at any depth (`*.md` is
  `**/*.md`), a leading `/` or `./` anchors it to the root, a glob with a `/` elsewhere starts at the root with `*`
  staying in one directory, `**/` is zero or more directories, and a glob that matches a directory matches everything
  under it. In git that's `git ls-files -z -- ':(glob)<glob>' ':(glob)<glob>/**'` (tracked files only); outside git
  the same globs are applied to the files on disk with `globset`. git's globs have no brace alternatives, so each
  `{a,b}` group is expanded by `pathspec/braces.rs` (#687: before, `src/{a,b}/**` matched nothing and a job skipped
  when those files changed): one git pathspec per alternative, and the disk walk and case check match the same
  alternatives (globset drops an empty one), with `//` folded as git folds it. A group inside another, an unpaired
  brace, more than 1024 alternatives, and a brace pattern that matches nothing but names a file with braces in its name
  are refused, `validate` included (`tests/input_braces.rs`, `tests/glob_inputs.rs`). Any other git error fails the command. A path is
  matched, hashed and used as a cache key as git writes it, with `/` (`pathspec::slash`), so on Windows a file a
  directory walk lists (`docs\guide\b.md`) matches and hashes as it would from git (#45); a link's text is read the
  same way there. Provider plugins are looked up with the platform's executable suffix (`plugin::provider_binary`,
  `cigen-provider-github.exe` on Windows).
- **Files by git object ID** (`src/hashing/files/objects.rs`, fast defaults PR 1, hash format 2): in a git work tree a
  regular file's digest is its mode, the blob ID `git add` would store, and what decides the bytes a checkout writes
  for that blob: its `text`, `eol`, `filter`, `working-tree-encoding`, `ident` and legacy `crlf` attributes (every
  one git's `convert.c` reads; `git check-attr`), a
  filter's driver config (`filter.<name>.*`: `clean`, `smudge`, `process`, `required`), and `core.autocrlf` and
  `core.eol` when set. A `.gitattributes` eol change or a filter's config change reruns the job though no blob moved,
  and so does `chmod +x`. On GitHub Actions, once the checkout guard has passed (`checkout_guard::trusted`: HEAD is
  `$GITHUB_SHA`; `git status --porcelain --untracked-files=no` found no tracked file changed, comparing the worktree
  with the index, refreshing stat-dirty entries by content, and the index with HEAD, with git's default stat checks
  whatever the repository's config says (`-c core.trustctime=true -c core.checkStat=default -c core.fsmonitor=false`,
  so a same-size edit with its mtime put back still shows); no entry is assume-unchanged, and every skip-worktree
  entry is absent from disk), the IDs and modes come from the index (`git ls-files -s -v`, read once) and attributes
  from it (`check-attr --cached`), without reading a file. Anywhere else (a laptop, CircleCI, a guard that failed, which
  already makes the hash a value used once) they come from the disk through `git hash-object --stdin-paths` (clean
  filters and eol normalisation applied, as `git add` does; run from the top level, which is where it reads paths;
  it drops a line's trailing CR and unquotes a line starting with `"`, so a name with a newline or CR, or starting
  with a quote, goes to its own `git hash-object -- <path>`; `hash-object` doesn't read the index, where `git add`
  keeps CRLF under `core.autocrlf` in a file whose index blob has it, so where its ID isn't the index's, `git diff`
  with git's default stat checks decides, and a file it finds unchanged takes the index's ID, #736,
  `tests/hash_crlf_blob_disk.rs`; the `--cache` entry is keyed on the index entry too),
  a few git processes per pattern (`FileHasher::prepare`), with the mode from the disk's exec bit on Unix unless
  `core.filemode` is false. So an edit nobody staged moves the hash, and a clean laptop tree hashes as CI does. A
  tracked file a sparse checkout left off the disk (skip-worktree) takes the index's ID; one
  simply deleted fails, as before. Links, submodules and files
  outside a git work tree are as below; a file outside one hashes by its bytes under its own tag. Every job hash and
  `cigen hash --pattern` digest includes `HASH_FORMAT` (2) beside the cigen version, so a pass recorded under the
  byte-hashing format is never found again: every recorded pass misses once. A file a step names that a sparse
  checkout left off the disk counts by the index's ID, as it would on disk (`cigen::tree`, PR 2b); on GitHub Actions
  the guard accepts a skip-worktree entry only when it's absent from disk (one on disk could hide an edit), and still
  refuses assume-unchanged. Tests: `tests/hash_git_objects.rs` (an unstaged
  edit, an edit before the hash step in CI, assume-unchanged and skip-worktree edits, a sparse checkout, `chmod +x`,
  an eol attribute, a clean filter's config, an untracked file under a glob, a tracked file `.gitignore` matches, a
  symlink retarget, CI and laptop agreeing) and `tests/mockci_git_objects.rs` (content, eol attribute and mode
  changes each run the job in mockci; an unrelated commit skips) and `tests/hash_git_objects_edges.rs` (a legacy
  `-crlf` attribute under `core.autocrlf=true`, a same-size edit with its mtime put back under `core.trustctime=false`
  or `core.checkStat=minimal`, files named `"b"` and `src/c<CR>`).
- **Planning reads through `cigen::tree`** (`src/tree.rs`, fast defaults PR 2a): every question a module or step
  asks about the project's files in `src/inputs` and `src/modules` (which lockfile, which version file, does the
  script a step names exist, the files under a local action) answers as CI's checkout would. An ignored file never
  counts; a tracked file counts with its content from disk; an untracked file git doesn't ignore counts as the disk has
  it (so before the first commit, every unignored file counts). Outside git, or for a path outside the work tree, the
  disk answers. The repository the project is in answers: a nested `.git` it doesn't track as a gitlink (a stray
  `git init`, an upstream cloned over a vendored copy) never does, and a file inside one isn't there; a submodule's
  index answers inside it (the nearest directory above the path with a `.git` that the outer index has as mode
  160000). Untracked files are listed one by one (never `--directory`, which prints a directory whose files are all
  ignored), so the snapshot and per-path answers agree (`tests/untracked_probes.rs` checks both). `files_under` leaves
  out a tracked file deleted from disk, as hashing does, and lists a skip-worktree one. A local action's escape check
  walks the tree's files too, following links to directories once each, so an ignored file there counts for nothing.
  `inputs::derive` opens a snapshot (reusing replay's), so each repository's listing is read once per job; elsewhere
  it runs one `git ls-files` per path (two for an untracked one). `tests/tree_reads_only.rs` fails any other disk
  read there, written through a type or an alias of one (`P::is_file(p)`), with `fs` from a `use std::` list, or
  through the `ignore` crate's walker included (a `// tree: <why>` comment waives one; only the item a
  `#[cfg(test)]` gates is skipped); the rust
  module reads its toolchain file through the tree too. Tests: `tests/tree_api.rs`, `tests/untracked_probes.rs` (an
  ignored lockfile, toolchain, version file or build output moves nothing, with the directory or its files ignored,
  or a negated pattern; an untracked, unignored file a step names does; a nested repository; a local action's
  ignored and deleted files).
  A skip-worktree file absent from disk is read from git (PR 2b, `src/tree/blobs.rs`): its mode and blob from the
  index, read once per repository while the index file is unchanged (`src/tree/index.rs`, `ls-files -s -v`), its
  bytes from one `cat-file --batch` and kept by object ID for the process (`src/tree/objects.rs`); a link (120000) is
  read and followed, through other absent entries too, at most 40 links (`MAX_LINKS`); a gitlink isn't a file, and a
  path with a merge conflict is unreadable. A tracked link on disk whose target the checkout left out is followed the
  same way, for reads; for hashing, a link's target file digests by object ID either way (below). A tracked link the
  checkout left out is hashed from git as on disk (`tree::link_text` gives its text from its blob; the link walk in
  `hashing/links/lexical.rs` expands left-out links the same way, as the kernel would, and a target off the disk is
  a file or directory by the index), so its digest is a full checkout's; one git can't give (a blob it can't fetch, a
  merge conflict) is `Unreadable`. These lookups match names exactly, so on a case-insensitive filesystem (macOS) a
  left-out link whose text differs from its target's name only in case is `Unresolved` in a sparse checkout though a
  full one follows it; the planner refuses a runner whose workspace folds case, so CI never hashes this way. Blobs a partial clone
  lacks are fetched in one `git fetch --filter=blob:none <promisor> <oid>...` (`src/tree/fetch.rs`, 1000 IDs a
  fetch): `tree::prefetch` takes every manifest a node workspace reads (and nested `.yarnrc.yml` files) in one batch,
  hashing takes the left-out links among a pattern's files in one batch, and the links under each wave of directories
  that directory links reach in one more (`tree::prefetch_links` in `tree/prefetch.rs`, from `prepare_objects` and
  `links/reached.rs`; `tests/sparse_links_hash.rs` counts the fetches: 3, from 9 one per link; Vite's lint job 2, from
  7); the IDs go to `git fetch --stdin`, and a single read fetches its own. The promisor is the one remote with
  `remote.<name>.promisor` or `partialclonefilter` (none or several is an error); the fetch runs with
  `-c http.followRedirects=false` and `GIT_TERMINAL_PROMPT=0`, first with git's own credentials, then, if `CIGEN_CHECKOUT_TOKEN` is set and the remote
  is `https://`, with it as `http.<the remote's normalised URL>.extraheader` through `GIT_CONFIG_COUNT` and the next
  `GIT_CONFIG_KEY_<n>`/`VALUE_<n>` only (never argv, never `.git/config`, keeping entries the environment has).
  Every other git cigen runs sets `GIT_NO_LAZY_FETCH=1` and drops `CIGEN_CHECKOUT_TOKEN` (`crate::git::command`);
  replay's checkouts drop `GIT_NO_LAZY_FETCH`, as checking an old commit out in a partial clone needs blobs.
  Attributes: before hashing, every `.gitattributes` the checkout left out is fetched
  (`tree::left_out_attributes`), so `check-attr` reads it from the index; one that can't be fetched fails the hash.
  `git hash-object` ignores a left-out one, so it then runs with `--attr-source=HEAD`, after `diff-index` shows every
  `.gitattributes` is `HEAD`'s and `ls-files --others --exclude-standard` lists no untracked one (else the files are
  unreadable). A failed fetch is split in halves down to the blobs the remote won't serve (`tree/fetch/bisect.rs`,
  after fetching the batch's first and last blob alone, and when both fail the blobs between them at once, tells a
  fetch failing for every blob apart; 32 more fetches at most), so one unservable blob costs only its file. Fetches run with `maintenance.auto=false` and `gc.auto=0`. The
  index's records are cached by the index file's size, time, inode and change time. A step-named script is read through the tree with a size cap
  (`tree::read_at_most`), so a left-out one still adds its toolchains. A file git can't give (a blob still missing, a
  loop, a link out of the repository) is a `tree::Unreadable` error, which the hasher turns into a value used once,
  so the job runs; any other failed read (git failing) fails the hash when a module asks, and makes it a value used
  once when a step's text asks. File hashing raises `Unreadable` too (a left-out link git can't give; attributes it
  can't pin down), and the job hasher, alone, tolerates it while it hashes a
  job's files (`hashing/files/unreadable.rs`): each such file digests to a placeholder and its reason goes into the
  job's hash as an unhashable pin, a value used once. It runs each such part through `tolerating`
  (`hashing/hasher/tolerating.rs`), which puts the file hasher back however the part returns, an error included. Every other caller of file hashing (replay, `cigen hash
--pattern`) still gets the error. A local action outside the sparse set whose steps use `$GITHUB_ACTION_PATH` can't
  be placed, so the hash is a value used once; either way the job runs. Tests: `tests/tree_blobs.rs` (a blobless clone hashes
  as a full checkout and fetches only the blob it reads; a full sparse clone reads without the network; a left-out
  file changing between commits moves the hash; a fetch that can't succeed makes the hash a value used once;
  promisor rules; links and a loop), `tests/tree_blobs_review.rs` (a left-out script's toolchains, a left-out
  `.gitattributes` eol change, kept links to left-out targets, a 200-member workspace in one fetch),
  `tests/tree_blobs_followup.rs` (an untracked `.gitattributes` beside a left-out one, a staged or index-only
  `.gitattributes` change each make the job run; a left-out link chain among the inputs hashes as in a full
  checkout), `tests/sparse_links_hash.rs` (every shape of left-out link, to a file, a directory with a link in it, a
  chain, through a directory link, out of the repository, dangling, hashes as a full checkout does, before and after
  changes; retargeting one or editing what it reaches moves the sparse hash; one whose blob can't be fetched makes
  the job run) and
  `tests/tree_blobs_token.rs` (a fake git: the token only in the environment, scoped to the exact URL, after any
  existing `GIT_CONFIG_COUNT` entries, redirects off, git's credentials tried first, never sent to a non-https
  remote, never in `.git/config`; every git call has `GIT_NO_LAZY_FETCH=1` and no token variable; a git that
  ended before reading the IDs still gets the token's try, with `src/tree/fetch/tests.rs` on the closed pipe, #598).
- **Submodules** (`src/hashing/files.rs`): `git ls-files` lists a submodule as one entry, its gitlink, and it hashes
  by the commit the index pins it to (`git ls-files -s`, mode 160000), checked out, empty or gone; nothing inside it
  counts. A listed directory that isn't a gitlink fails with that message. A glob that could match a path inside a
  submodule lists its gitlink too (`pathspec::list_inputs`, `src/pathspec/gitlinks.rs`, after dropping empty and `.`
  segments, and any `..` counts as reaching; only for patterns the user wrote, so a leading `**` or a bare name
  cigen widens to `**/x` counts every submodule's pin, while the patterns cigen adds, `**/package.json` and modules'
  inputs, count a gitlink they match or that their literal leading segments reach inside, `web/pnpm-lock.yaml` for
  `web`: `hashing::patterns::Reach`, `pathspec::list_derived`). Tracked symbolic links to directories (mode 120000, from
  the same `ls-files -s`, `gitlinks::Entries`): `git ls-files` doesn't descend through a link, so
  `pathspec/through_links.rs` walks each one a glob could reach inside: the tracked files under its target, named by
  their path through the link (`linkdir/deep/db.yml`), are matched against the glob, and each match is listed by its
  real path, which hashes by object ID in a full or sparse checkout; nested directory links are walked too (16 deep). A
  link to a file isn't (`ls-files` matches its own name); a link to a submodule or inside one is listed itself; one
  cigen can't follow (dangling, out of the repository, a loop) isn't. Links the glob already lists are skipped, the rest
  prefetched in one fetch. Excludes don't walk links: matched through one, an exclude could drop a file the include
  names by its own path (a false skip in #524's round 3), so it matches real paths only, over-matching behind a link
  (#517, #524's review; `tests/glob_through_links.rs`: matching only, `linkdir/*.yml` not reaching deeper, an exclude
  through a link dropping nothing named directly, file and dangling links not counted, a retarget, full and sparse).
  Each link a glob matched a file through counts by its text too (`Through::links`, hashed after the files): adding or
  retargeting a link onto files the glob already lists by their real paths reruns the job (#539). So does a link out of
  the repository that the glob's leading folders name (`ext/**`), though cigen can't see behind it. Round a loop of
  links (a link whose target the walk is already inside) it walks on while the glob could match inside
  (`d/self/self/*.yml`), up to 16 links deep, and lists nothing at the limit, since everything in the loop has been
  walked; so biome's `node_modules` fixture loop counts nothing. Past 10,000 names built inside loops (`MOST_IN_LOOPS`,
  a folder with two links to itself under a `**` glob) it lists the link instead. `cigen explain` lists each counted
  link as `link <path> -> <text>` (`tests/glob_link_texts.rs`).
  Outside git, where no pin can be read, any hash of a project whose `.gitmodules` lists a submodule fails
  (`gitlinks::refuse_outside_git`, from `pathspec::list`, `pathspec::files_under` and `gitlinks::pins`), whichever way
  an input reaches it; `gitlinks::pins` swallows only "not a git repository" and fails on any other git error. A file a
  step names inside a submodule, and a local action (`uses: ./tools`) that is one or sits inside one, counts its gitlink
  (`src/inputs/step_files.rs`). A link to a directory holding one hashes it the same way, and a link whose target is a
  submodule or inside one hashes by its pin, checked out or not, lexically when the target doesn't exist, walking a
  chain of links one component at a time (`src/hashing/links/lexical.rs`). A link whose path passes through a submodule
  and out again with `..` (`e2e/assets/src/../../t.ts`) hashes its target as usual and counts the pin of each submodule
  it passed through. A module whose path is inside a submodule reads its lockfile from disk, so it needs submodules
  checked out before the hash step: deinitialised, hashing fails, saying so (`modules::in_unchecked_submodule`).
  `cigen explain` lists each counted submodule as `submodule <path> at <pin>`, apart from a pattern's files. A job
  whose checkout brings in submodules (`submodules` anything but `false`, in its `checkout:`, or in an
  `actions/checkout` step in its steps or its commands, or a run step with `git submodule`,
  `checkout_options::checks_out_submodules`) hashes every submodule's pin as a derived file (`inputs::derive`), which
  `explain` labels `submodule pin`, as it does a submodule a step names, and `.gitmodules` (`submodule settings`): a new
  `url` or `update = none` changes what the checkout fetches at the same pins. A pin fixes the submodule's own
  submodules too, so `recursive` needs nothing more. A step of a local composite action the job uses counts the same
  way, in an action that action uses too (`Walk::action_submodules`, set as `action_steps` reads each step with its
  inputs filled in, #721). `git submodule` counts after git's global options and their values
  (`checkout_options::git_submodule`). `git submodule update --remote` may move a submodule past its pin, and so may a
  `foreach` command that can move it (`strict/git/foreach.rs`). Only a listed git subcommand leaves the pin alone
  (`status`, `log`, `fetch`, `clean`, `config`, `reflog`, `repack`, `prune`, `remote` and the like, `lfs` but
  `migrate`, `tag -l`, a `branch` without `-f`, `-m` or `-c`, a `checkout`, `reset` or `restore` with no ref or `-s`,
  and `submodule update` without `--remote`, `--merge` or `--rebase`). Anything else counts as moving it: `pull`,
  `cherry-pick`, `checkout origin/main -- .`, `checkout -`, a program other than git, and text it can't read (a lone
  `&` included). The strict reader refuses those as
  `SubmoduleRemote`, before git's other options, and `strict_inputs: false` doesn't set that aside (`strict/git.rs`
  `refuse_submodule_moves`). Other `foreach` commands (`git clean -ffdx`, `git lfs pull`) are refused as running a
  command, which it does set aside.
- **Symlinks** (`src/hashing/links.rs`): a tracked symlink is a file of its own, as in git, and hashes by its text
  (`read_link`), where it resolves as a path in the repository, and what it resolves to: a file inside git digests as
  an input file does, by its blob ID, mode and the attributes that decide its checkout bytes (`files/objects.rs`,
  `FileHasher::object_digests`, a directory's files in one batch), so an eol or filter change moves it, on disk or
  left out by a sparse checkout alike; outside git, its bytes. A directory digests every
  tracked file it reaches, following links inside it with each directory visited once. "Inside" is git's top
  level (the project directory outside git), so a project below the repository root follows links into the rest of
  it. A link that leaves the repository or doesn't resolve (dangling, or a loop) hashes by its text with a marker for
  which. The repository's tracked files are listed once per process and each directory's reach is computed once, so
  hashing is linear in what links reach, and no digest depends on what was hashed before it. Hashing never fails on a
  link.
- **Run traces** (`cigen trace`, `src/trace/`, `src/commands/trace.rs`, #498): reads a GitHub Actions run through the
  REST API (`trace/github/`: the run, or the attempt a URL names (`/runs/<id>/attempts/<n>`, its own start and commit),
  its attempt's jobs 100 a page by `page=` until a short page rather than the `Link` header, warning when `total_count`
  differs, and the workflow file at `head_sha` through the contents API, its path percent-encoded; `trace/run_ref.rs`
  parses the run's URL or ID) and writes a Chrome trace (`trace/mod.rs`): time zero at `run_started_at` (the attempt's
  start), one track per job in start order, named with its runner, holding a `queued` span (created to started), the
  job, and its steps clamped inside it (no span runs backwards); a job that never started is an instant marker; a run in
  progress is titled so, its running jobs and steps ending when it was read. Track 0, `critical path`, repeats the jobs
  from the one that finished last back through the need that finished last (`trace/needs.rs`, `Needs::lookup`, maps a
  run's job names to the workflow's ids, in steps: the name exactly (an id or `name:`); then a `name:` with `${{ }}` as
  a pattern whose expressions match any text, together with the forms the run adds (a reusable workflow's
  `caller / job`, a matrix instance's `name (values)`) exactly; then those forms as patterns; two jobs in one step are
  `Ambiguous`, never guessed); a path job the file doesn't name, an ambiguous one, or a need no job matches is a
  warning, saying which. Without the workflow file the path is the last job, with a warning. The base is
  `GITHUB_API_URL`; the token (`GH_TOKEN`, then `GITHUB_TOKEN`, trimmed, refused when it isn't one printable word) goes
  only to an HTTPS base or this machine, redirects off: a 3xx names its `Location`, and a spent rate limit names its
  reset (and the 60-an-hour limit without a token). Not yet: a cigen planner's run or skip and hash per job, CircleCI.
  Tests: `tests/trace_command.rs` (a stand-in API: two pages, the token on every request, the critical path through
  `needs`, a missing workflow file, an unknown run, the token refused for plain HTTP; #511's review: 150 jobs with no
  `total_count`, a short count, a redirect, a spent limit, a malformed token, a run in progress from its attempt's
  start; round 2: an older attempt's URL), unit tests in `src/trace/tests.rs` (expression names, the whole name's
  pattern first, clamped spans), `trace/github/` and `trace/run_ref.rs`.
- **Running git** (`src/git.rs`): every git command cigen runs carries `-c safe.directory=<repository root>`, so it
  works in a checkout owned by another user, as in CI container jobs.
- **Module caches save only on `save_branch` on GitHub** (#493, `src/modules/save_branch.rs`): `rust`, `node`, `ruby`,
  `python`, `playwright` and `kache` restore on every ref and save only when
  `github.ref == 'refs/heads/<save_branch>' && <recording_event()>`. Unset, `save_branch` is the repository's default
  branch, and the ref test is `trusted_push`'s,
  `github.ref == format('refs/heads/{0}', github.event.repository.default_branch)`, or'd with
  `github.event_name == 'schedule'`: a schedule's payload has no `repository`, but it always runs on the default branch.
  So only a `push`, `workflow_dispatch` or `schedule` on that branch saves, and a merged pull request's `closed` run
  into it: GitHub gives that run `refs/heads/<base>` and the merge commit, where an open or unmerged pull request's ref
  is `refs/pull/<n>/merge` (cigen-dev/pr-closed-ref-probe runs 48235727658 and 48235849744; GitHub's docs say the head
  branch, which is wrong). A merge group's ref is `refs/heads/gh-readonly-queue/<base>/…`. kache's remote writer keeps
  `<ref test> && github.event_name == 'push'`. Pull requests stop evicting the default branch's entries from the
  repository's 10 GB cache. `save_branch: "*"` drops the ref check but keeps the trusted-trigger one (refused by
  `kache`, and on CircleCI by `ruby`, `playwright`, `node` and `rust`). The parameter is in each module's resolved
  parameters (`null` when unset), so the hash covers it. CircleCI is unchanged: a step can't be skipped there without a
  pipeline value, which would stop the job being planned, and its cache has no 10 GB eviction. CircleCI has no value for
  the default branch, so an unset `save_branch` is the config's `default_branch` there (#1090; `node` and `rust` don't
  use it on CircleCI). Unit tests per module pin the exact conditions; `tests/module_ruby.rs` runs a pull request in mockci
  that restores `main`'s gems and saves nothing, and, with the repository's default branch `trunk`
  (`Simulator::default_branch`), a push to `trunk` that saves and one to `main` that doesn't.
- **Modules** (`src/modules/`): a job lists them under `modules:` (`- rust` or `- rust: { components: [clippy] }`).
  Before a provider sees the config, each module expands into ordinary steps around the job's own (after the checkout
  and the skip check, and after the job's steps for CircleCI's `save_cache`). A `- modules: [names]` or
  `- modules: all` step in the job's own `steps:` (`Step::Modules`, `src/schema/placement.rs`) puts those modules'
  steps there instead (`expand_jobs`); `CigenConfig::validate` refuses one that names a module the job doesn't list,
  places one twice, sits in a job with no modules, or would run a module before one it `requires`
  (`module_placement`). A command whose steps hold one is put into each job that uses it, its parameters filled in
  (with CircleCI's rules, keeping its `\<<` escape, when the config generates for CircleCI) and checked first: an
  undeclared or missing one, a value its `type` or `enum` doesn't allow, a `type: steps` parameter, or on CircleCI a
  passed `<<` it can't read as a tag or `<< parameters.* >>` (`pipeline.*` and `matrix.*` pass through; a value that's
  wholly one matrix key, of the job's `matrix:` or its GitHub `strategy.matrix`, is checked per value, and a key
  whose values cigen can't read isn't; on CircleCI the filled text is checked again, for a tag a value and the text
  around it make), is an error naming the command and the job (`config/inline_commands/resolve.rs`). It's dropped from
  `commands` (`config/inline_commands.rs`, #436, `tests/command_modules.rs`, `tests/command_modules_refusals.rs`), so
  it's never a CircleCI command; a job using it with no modules, another command using it, or a call inlining can't
  put in (nested in a `when:`, or `- name: <scalar>`, `inline_commands/nested.rs`) is a `module_placement` error, and
  a placement error about a marker it put in names it, at the job's step that calls it, as every other step is shown at the step the job wrote (`Job.step_sources`). Before any of that, a step that calls a command no one defines, in a job's
  steps, its `when_skipped:` steps or a command's steps (and inside a CircleCI `when:` or `unless:`), is an
  `unknown_command` error naming the command, the job or command whose step calls it, and the file
  (`config/command_calls.rs`, #763, `tests/unknown_command.rs`). A call is `- name` or `- name: {…}`; CircleCI's own
  steps, GitHub's step groups, the CircleCI provider's `cigen_shallow_checkout`, an orb's `orb/command` and a name with
  `<<` or `${{` in it aren't looked up. A call to a command that failed to parse counts as defined (#767): its own error is the one to fix. YAML files carry no line numbers, so the error gives the key path. Where
  the markers are goes into the job's hash (its steps) and the modules digest; a job with
  none digests as before. Loading the config checks every job's modules
  against the registry and the project, so an unknown module or parameter, a module's own complaint (no `Cargo.toml`
  in `path`), a module listed twice or before a module it `requires` is a config error with the job's file, the key
  path and the fix, which `cigen validate` reports with the rest. The check expands each module for every configured
  provider and defines its services the way `generate` does (`src/config/modules.rs`, `src/config/services.rs`), so an
  expansion error (CircleCI services with no job image) or a service the job also names itself is a config error at
  the module, and `validate` passes only what `generate` accepts. A module whose package manager finds no lockfile
  (`Module::missing_lockfile`: rust's `Cargo.lock` in `path` or above, node's manager's lockfile in `path` or above,
  ruby's beside the Gemfile; node and ruby refuse a frozen install or cache without one, so only `install: false`
  reaches it) picks its dependencies' versions when the job runs, so a new release changes no hash: `cigen validate`
  warns once per missing lockfile, naming the jobs (`lockfile_missing`, `src/modules/lockfile_note.rs`, #342), and
  `cigen explain` notes it beside the lockfile's pattern (`lockfile_notes` in its JSON). Only a note: hashing never
  calls it, and `tests/lockfile_notes.rs` pins the hashes from before it. The registry in `src/modules/mod.rs` is the catalogue; each module's directory holds its
  `README.md` and `SKILL.md`, and `src/modules/README.md` is the generated index. The generated hash step passes
  `--modules-digest`, the digest of the job's module expansions at generation (the steps only, not the modules'
  parameters, which the hash covers on its own), and `cigen hash` mixes it into the hash and warns when its own
  expansion differs, so a config generated by another cigen never reuses a pass. A
  module's spec names the modules the job must list before it (`playwright` needs `node`); generation fails otherwise.
  Modules:
  - `node`: installs Node from `.nvmrc` or `.node-version` (both, when they name the same version, a leading `v`
    aside: setup-node reads `.nvmrc` and both are hashed, `Version::File::also`; two that disagree fail naming the
    file to change, #368, `tests/node_version_files.rs`), or a `nodejs` line in `.tool-versions` under the same rule
    (`node/tool_versions.rs`; only a file with that line pins Node or becomes an input; a line setup-node can't read,
    with a comment or a second version, passes the version itself; #594, `tests/node_tool_versions.rs`) (or
    `version:`, which version files beside it must match after the same `v`-only normalisation, all hashed through
    `Version::Given::files`, a mismatch naming each; or the image's with `preinstalled`) and
    the package manager `packageManager` pins (npm, pnpm through
    `pnpm/action-setup`, Yarn through Corepack), or Yarn 1 without `packageManager`: a `# yarn lockfile v1` header
    and an exact `yarn 1.x.y` line in `.tool-versions`, installed with `corepack install --global` and hashed through
    that file (`node/yarn1.rs`; unpinned, it refuses; what else Corepack 0.36 reads in `path` and above is checked in
    `node/corepack_scope.rs`: a `packageManager` above `path`, a `devEngines.packageManager` that isn't yarn at the
    pinned release, a `.corepack.env`, each refused; a Yarn project's `.yarnrc` `yarn-path` target is an input and must
    be tracked, `node/yarnrc.rs`, `tests/node_yarn1.rs`), runs a frozen
    install and caches downloads (`restore_cache`/`save_cache` on CircleCI). On GitHub setup-node's own cache is off
    (`package-manager-cache: false`, since it saves on every ref) and `node/cache.rs` asks the package manager for
    its cache folder as setup-node does, restores it with `actions/cache/restore` keyed as setup-node keyed it (OS,
    architecture, package manager, lockfile hash; a prefix fallback), and saves it right after the install (after the
    job's steps with `install: false`) only under `save_branch`'s condition (`node/tests/cache.rs`).
    On CircleCI, Node comes from the job's image, which must be a `node` or `cimg/node` image tagged with an exact
    version the pin takes in (`cimg/node:22.12.0` for `22` or `>=20 <23`): a tag outside the pin, a tag that moves
    (`22`, `lts`, `current`, none) or a pin cigen can't check against a tag (`lts/*`) fails generation. A digest pins
    the image, so its tag only has to match. It installs the pinned Corepack rather than an image's own. It adds every tracked
    `package.json` under `path`, and in `path` and each folder above it the lockfiles, workspace and package manager
    config, the pnpmfile, Yarn's plugins, releases and cache, patches and the version files, nested package manager
    config under `path`, and files the config names elsewhere (a `pnpmfile`; Yarn's `yarnPath`, plugin paths,
    `cacheFolder`, `patchFolder`, read from nested `.yarnrc.yml` files too), to the job's inputs. It also adds the files
    the manifests point the install at (`manifest/`): pnpm's `patchedDependencies` and Yarn's `patch:` paths, a
    `file:` tarball or every tracked file in a `file:` directory (or npm's bare `./` path), a `link:` or `portal:`
    package's `package.json`, and Yarn's `exec:` scripts, read from the `package.json` files in and above `path` and
    under it and from `pnpm-workspace.yaml` in and above it, and followed into each local package's own `package.json`.
    A path through a symbolic link git tracks is read where the link leads, and each link on the way is an input
    (`manifest/links.rs`, #445), hashed with everything it reaches: with `web/vendor -> ../packages`, a change to any
    package there reruns the job. A link a sparse checkout left out is read from git (`tree::link_text`), so a local
    package through it is followed as in a full checkout (`tests/module_node_sparse_links.rs`). A link that leaves the
    project, is absolute, dangles or loops makes the path one cigen can't hash, so the job runs; that includes a link
    that leaves a project below the repository root but stays in the repository, which could be followed and isn't.
    Yarn's percent-encoded `patch:` sources and paths are decoded. Manifests the install reads (in and above `path`,
    workspace members, followed local packages) are strict: a path outside the project or invalid JSON fails
    generation (a path that leaves it through a symbolic link warns and runs the job instead). Other manifests under
    `path` (fixtures) are read leniently. A referenced file git doesn't track, or a form cigen can't read, makes the job
    run every time with a warning (`FloatingPin::unhashable`). A linked package's source is left to `inputs`; remote
    specs, `git+file:` included, are pinned by the lockfile.
  - `apt` (#1085, unreleased, on main): installs `packages:` with `apt-get update` and `apt-get install -y`, on Linux
    only (GitHub `if: runner.os == 'Linux'`, CircleCI a `uname` test), through `env ${SUDO:+"$SUDO"}`. Each entry is a
    Debian package name with an optional `=<version>`, checked at load (`apt/package.rs`), so no shell text reaches the
    step; the list is sorted, and one name with two versions is an error. The sorted list, `deb_cache` and
    `save_branch` are its resolved parameters, so a changed list or pin reruns the job. A package the mirror moves on
    doesn't: the planner can't see the mirror's versions (#1126, documented as a limit). With `deb_cache` (the
    default), apt keeps its downloads in `~/.cache/cigen-apt-debs`, keyed by the architecture, the OS release and a
    digest of the list, through the `.deb` cache code it shares with `playwright` (`modules/debs.rs`): each module has
    its own folder, apt setting and keys, so a job can list both (`tests/module_apt.rs` runs the two in both orders).
    CircleCI's key files are under `/tmp/cigen/apt`, out of the checkout. `tests/module_apt.rs` and
    `tests/module_apt_circleci.rs` run it in mockci.
  - `playwright`: reads the installed Playwright's version, caches `~/.cache/ms-playwright` under it and the OS release
    (macOS's major and minor version on macOS, where the version step links `~/Library/Caches/ms-playwright` to the
    cached directory unless one is there already), and installs the browsers. On Linux it installs their system packages
    with apt keeping the `.deb` files in a cached directory, which an always-run step prunes to the packages installed;
    only `save_branch` saves it, under a key named for those packages, so it follows the mirror, and each set of
    browsers has its own caches. On GitHub the browser cache is `actions/cache/restore` before the install and
    `actions/cache/save` after it, and both saves take `save_branch`'s condition (`playwright/tests/save.rs`); CircleCI
    refuses `save_branch: "*"`. Root runs apt without `sudo`, step ids carry `path`, and a workspace member takes the
    package manager from the workspace root. It adds `package.json`, `playwright.config.*` and the lockfile to the job's
    inputs. `chrome` and `msedge` install the vendor's current stable globally, and apt's package versions aren't
    pinned: neither is in the hash. On CircleCI (`playwright/circleci.rs`) the version step writes the key parts to
    files the keys `checksum`, in the job's checkout (`path`'s `node_modules/.cache/cigen-playwright`), and both caches
    are saved per branch (`<prefix><branch>~`) and restored from the job's branch, then `save_branch`'s;
    `tests/module_playwright_circleci.rs` runs it in mockci (a new Playwright reruns the job and restores no browsers,
    and feature branches never restore each other's caches).
  - `rust`: installs the toolchain `rust-toolchain.toml` names (or a channel) with `rustup`, adds components and
    targets, and caches with `Swatinem/rust-cache` (GitHub; `save-if` is `save_branch`'s condition, `rust/cache.rs`)
    or `restore_cache`/`save_cache` (CircleCI, key `cargo-v2-`: from `~/.cargo` only `registry/index`,
    `registry/cache` and `git/db`, and `target/` pruned before the save of the workspace crates and the incremental
    folders, with `CARGO_INCREMENTAL=0` unless the job sets it, `rust/circleci_prune.rs`,
    `tests/rust_circleci_prune.rs`). The install
    step then runs `rustc`, `cargo` and the requested components' tools (Miri's as `cargo miri --version`, since
    `cargo-miri` exits 1 run by itself); if the install or one of them fails (a
    partial toolchain on the runner image), it uninstalls the toolchain, installs it once more, and fails clearly if
    that fails too. A job's `toolchain:` beside a toolchain file wins for that job (#447): the step installs that
    channel and sets `RUSTUP_TOOLCHAIN` (`$GITHUB_ENV`, CircleCI's `$BASH_ENV`), which rustup reads before the file,
    and the module's resolved settings name the file it overrides (only then, so other jobs' hashes don't move). It
    adds every tracked `Cargo.toml` under `path`, and `Cargo.toml`, `Cargo.lock`, the toolchain files and
    `.cargo/config.toml` in `path` and each directory above it, and the same files at any depth under `path` (a nested
    workspace such as a fuzz crate reads its own), to the job's inputs. A floating toolchain (the default `stable`
    included) is resolved when hashing (see derived inputs).
  - `services`: Postgres, Redis and MySQL as service containers (an `Expansion` can add services, which
    `src/modules/service.rs` defines in the config and names in the job). A version (the official image's tag, never a
    default) or an image is required; the tag resolves to its digest when the job hashes, as every image does
    (`floating()`). GitHub gets TCP health checks, a free host port, and a step that sets `DATABASE_URL` (or the
    variable `database_url` names; `false` for none), `PG*`, `REDIS_URL` and `MYSQL_*` from the `job` context (the
    service's name in a container job, `127.0.0.1` and the published port on the runner). CircleCI gets secondary
    images, needs a container `image` (a runner label such as the default `ubuntu-latest` is an error), and waits for
    each port with bash's `/dev/tcp`. A Postgres password may be any printable text but `${{`, `<<` and whitespace
    beyond ASCII's (U+2028, which YAML parsers read differently) (#446): it's percent-encoded in `DATABASE_URL` and
    quoted in the line that sets `PGPASSWORD`, written with `printf '%s\n'`, since a container job's `sh` may be dash,
    whose `echo` expands backslashes (`kinds::password`, `expand::double_quoted`, `in_bash_env`;
    `services/tests/password.rs` runs GitHub's lines in `sh` and bash and CircleCI's in bash). Other credentials stay
    letters, digits, `.`, `_` and `-`. MySQL gets `~/.my.cnf`, since its client takes no user from the environment.
    MySQL's health check runs
    `mariadb-admin ping || mysqladmin ping` (#435): MariaDB 11.0 and later ship only `mariadb-admin` and MySQL only
    `mysqladmin`, so a MariaDB `image` gets healthy too (checked by hand against mysql 8.0, 8.4 and latest, mariadb
    10.6, 10.11, 11.4 and latest). Unless `durable: true` (#494, `services/durability.rs`), each server's flush on
    every commit is off: Postgres `fsync`, `synchronous_commit` and `full_page_writes`, MySQL
    `innodb_flush_log_at_trx_commit = 0` and `sync_binlog = 0`, Redis `save ''` and `appendonly no`. Both providers
    start each server with them as the service's `command` (#541; a list on CircleCI, one string on GitHub, whose runner
    splits it at spaces and reads `""` as an empty argument and `''` as two quote characters): flags alone for Postgres
    and MySQL, which their entrypoints, official and `cimg`, pass to the server; MySQL also gets
    `--innodb-doublewrite=OFF`; Redis's starts with `redis-server`, since `cimg/redis` has no entrypoint and would run
    `--save` as a program, and the official Redis and Valkey images run it too. Start flags need no login, so any root
    password works, and GitHub's health check only checks readiness. Checked on a hosted runner with a hand-written
    workflow (cigen-dev/services-durability-probe, branch `command-541`: postgres 17; mysql 8.4 with a random root
    password and mysql latest; mariadb 11.4 with a hashed root password; redis 7.4 and valkey 9, with and without the
    server's name), each reading its settings back. Until #541 the GitHub health check changed them at run time, which
    left doublewrite on and refused a random or hashed root password. No tmpfs data directory: Postgres 18 moved `PGDATA`,
    and with no flushes writes stay in the page cache. The speedup isn't measured on a real project yet. A module's
    service belongs to its job: one that another job (another entry of a `matrix:`, with a matrix value as the version)
    or the top-level `services` defines differently is kept under `<name>@<job>` in the config's `services` and rendered
    and hashed under its name (`modules::service_id`; #319). One also named in the job's `services:` (GitHub ignores
    case) is an error. A service's `port: default` publishes its own port on a GitHub runner (`6379:6379`) and
    `variables: false` sets none of its variables (#322); both are in the module's parameters, so in the hash. A
    service's `credentials: { username, password }` (#241) become GitHub's service `credentials` (the password one
    `${{ }}` expression) or CircleCI's image `auth` (the password `$VAR`), checked per provider. They stay out of the
    hash: `Service::credentials` isn't serialized into the expansions, `services::hashed_job` drops them from the job's
    `modules:`, and the `service:<name>` digest drops a definition's `credentials` (a top-level service's too). The
    CircleCI provider renders a top-level service's `credentials` as `auth`, and its `entrypoint` and `command` as
    written (#494; they were dropped before). The `service:<name>` digest is the definition with
    `inputs::SERVICE_RENDERING` (2 since #494), bumped when a provider starts rendering a key it dropped, so a job that
    passed without it reruns once.
    A top-level service's `credentials` are checked the same way, for every provider the config generates for
    (`check_top_level`, called from `src/config/services.rs`), and must have no surrounding spaces, as they're written
    as given; the module's are written trimmed.
  - `kache` (after `rust`): caches Rust compiles with kache, at a pinned release (`version`, default the module's
    pin) that a new cigen may move. GitHub: `kunobi-ninja/kache-action` pinned to a commit, the store in the Actions
    cache under `kache-<job>`, saved only on `save_branch` (the default branch unless set) under a trigger in
    `cigen::github_events` (the same list as pass records),
    no PR comment, and `continue-on-error: true` with a next step that
    clears `RUSTC_WRAPPER` when it failed, so a failed setup compiles without kache. CircleCI: `restore_cache` of
    `save_branch`'s store, a run step that downloads the release archive, checks it against the checksum pinned for
    the default version (the release's `.sha256` for another) and only then sets `RUSTC_WRAPPER`, and after the steps
    `kache daemon stop` and `save_cache` under the job, branch and revision; on
    other branches the shell (`$CIRCLE_BRANCH`, no pipeline value) empties the store before the save. Both set
    `KACHE_ADAPTIVE_INCREMENTAL=0`. Every `.kache.toml` is an input. With `remote` (an S3-compatible bucket, region,
    `https://` endpoint and prefix, all in the hash), kache shares compiles through the bucket, with the keys from the
    `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY` secrets. GitHub: kache-action's `s3-*` inputs; the job names
    `write_environment` (`kache-write`, `null` for none) only on a push to `save_branch`, with `deployment: false`, so
    that environment's write keys replace the repository's read-only ones there alone, and `save-cache` (which turns S3
    uploads off) follows the same condition, with `github-cache: false` and no `cache-key-prefix` (kache-action reads
    an empty `s3-bucket`, such as a secret's on a fork's pull request, as no S3, and would fall back to one Actions
    cache key every job shares); a module key the job's own `github:` sets is refused
    (`Expansion::github_job`). CircleCI: a `KACHE_CONFIG` file with the remote, read-only (and
    `KACHE_REMOTE_READONLY=1`) off `save_branch`. GitHub only (CircleCI refuses them, `Remote::github_only`): a remote
    value may be exactly `${{ vars.NAME }}` or `${{ secrets.NAME }}`, passed as written and hashed as the expression,
    not its value (`expression`); `remote.access_key_secret`/`secret_key_secret` rename the key secrets,
    `remote.write_access_key_secret`/`write_secret_key_secret` (both or neither, each unlike its read name, and only
    with a `write_environment`) name write keys of their own, each key rendered as one expression
    `${{ secrets.<write> || secrets.<read> }}` so only the job naming the environment gets the write secret, and
    `manifest_key` (only with `remote`) sets kache-action's `manifest-key`, all in the hash only when set, so other
    jobs hash as before (`src/modules/kache/remote_tests.rs`, `write_keys_tests.rs`, `tests/module_kache_remote.rs`,
    `tests/module_kache_write_keys.rs`). No other remote stores,
    and no Windows yet.
  - `ruby`: Ruby, a frozen `bundle install` and the gem cache. The version comes from `version:`, else `.ruby-version`
    or a `ruby` line in `.tool-versions` in `path` or the nearest folder above it (both in one folder when they name
    the same Ruby, a `ruby-` prefix aside: setup-ruby reads `.ruby-version`, both are inputs, `Version::File::also`;
    two that disagree fail naming both, #593, `tests/module_ruby_version_files.rs`; `version:` beside them must name
    the same version, trimmed and a `ruby-` prefix aside, or it fails naming each value: setup-ruby gets `version:`,
    every file is an input, `Version::Given::files`, as in the node module); nightly builds (`head`, `ruby-head`,
    `debug`, …) and `system` are refused, since they change under one name. Gems go to `<path>/vendor/bundle`, cached
    under a key with the Ruby that runs, the OS release, the Bundler groups and the lockfile, saved right after the
    install, after `bundle clean`. The groups are `without`, `with` and `only` (`BUNDLE_WITHOUT`, `BUNDLE_WITH`,
    `BUNDLE_ONLY`; `only` with either other is an error), and for each one the module leaves empty, the variable as the
    job sets it, read at run time, with Bundler's local config (`.bundle/config` in `path`, or
    `$BUNDLE_APP_CONFIG`), which Bundler reads first (a checksum in a step output on GitHub, lines of the key file on
    CircleCI).
    GitHub: `ruby/setup-ruby` pinned to a commit, with `ruby-version` unless the version
    file is in `path` (setup-ruby reads it then); a step sets `BUNDLE_PATH`, `BUNDLE_FROZEN` and the groups in
    `$GITHUB_ENV`; `actions/cache/restore` and `save`, the save only under `save_branch`'s condition and on a miss. A
    loose version (`3.4`) resolves from the pinned commit's version list, so on GitHub-hosted runners it
    changes only with the commit, which is in the hash. CircleCI: Ruby from a `ruby` or `cimg/ruby` image whose tag
    is an exact version within the pin (a moving tag like `3.4` is refused unless the image is pinned by digest; else
    `version: preinstalled`); a step sets the same variables in `$BASH_ENV` and records the Ruby and OS release in
    `/tmp/cigen/ruby[/<path>]/ruby-key`, out of the checkout; each branch saves under its own name and restores its own
    or `save_branch`'s gems.
    Inputs: `Gemfile`, `Gemfile.lock`, `gems.rb`, `gems.locked`, `*.gemspec`, `.bundle/config`, `.ruby-version` and
    `.tool-versions` in `path` and above it, and the gemspecs of the lockfile's path gems, by the source's `glob:` or
    Bundler's default `{,*,*/*}.gemspec` (one outside the repository is an error); never the installed gems.
  - `python` (unreleased, on main; GitHub only): Python from `actions/setup-python` and, with uv, uv from
    `astral-sh/setup-uv`, both pinned to commits; the install (`uv sync --locked` with `--group` and `--extra`, and `--all-packages`, `--all-extras` and
    `--only-group` from `all_packages`, `all_extras` and `only_groups` (#784; uv's refused pairs are refused), or
    `python -m pip install -r` for each of `requirements`); and the download cache. `install: false` installs Python
    alone: `cache` defaults to `install`'s value, and with no `uv.lock` or `requirements.txt` the manager is pip,
    which installs nothing (#869). Python's version comes from
    `version:`, else `.python-version` in `path` or the nearest folder above it, else `requires-python` in
    `pyproject.toml` (`src/modules/python/version.rs`); uv's from `uv_version:`, else `required-version` in the nearest
    `uv.toml` or `[tool.uv]` in `path` or a folder above it, as uv finds them, else `latest`.
    A loose version floats (`src/hashing/floating/python.rs`, `pyspec.rs` with
    `pep440_rs`): the hash resolves it to the newest stable release in actions/python-versions' manifest or Astral's
    uv release list (`CIGEN_PYTHON_VERSIONS_URL`, `CIGEN_UV_VERSIONS_URL`), the planner records it under
    `python:<spec>` and `uv:<spec>`, and the setup actions install the resolved release (output
    `python_release_<digest>`, `uv_release_<digest>`). Other Pythons (#783, `tests/module_python_flavors.rs`): a
    version with no stable release takes its newest prerelease under the manifest's name, with setup-python's
    `allow-prereleases`; `3.14t` (3.13 on) resolves its base and adds the `t`; PyPy (`pypy3.11`) resolves from PyPy's
    `versions.json` (`floating/pypy.rs`, `CIGEN_PYPY_VERSIONS_URL`) to `pypy3.11-v<release>`, and uv gets the
    interpreter's path. A cigen `matrix:` version resolves per instance. pip
    needs every requirement pinned with `==` or `===` (`requirements.rs`): a loose one, a URL, a path, `-e` or an
    unknown option makes the job's hash used once, naming the line; `-r` and `-c` files are read the same way and
    become inputs. pip installs with `--no-deps` then runs `pip check`, so the job gets exactly the hashed set and
    fails when the files aren't the complete set (#462's review: `pytest==8.3.4` alone floated pluggy, iniconfig and
    packaging). `pip check` ignores extras: `requests[socks]` without `PySocks` passes, the same set every run, so
    not a false skip; the docs say to list an extra's dependencies. Its cache key covers the `-r` and `-c` files too.
    Build backends float under both managers, a known gap the README lists. uv.lock's path dependencies add their
    `pyproject.toml`, `setup.py` and `setup.cfg` (`uv_lock.rs`). The cache (`UV_CACHE_DIR` or `PIP_CACHE_DIR` under
    `$RUNNER_TEMP`) restores by OS, architecture,
    package manager, the Python that runs and the lockfile, and saves after `uv cache prune --ci` only under
    `save_branch`'s condition; setup-python's and setup-uv's own caches stay off
    (`integration_tests/module_python`, `tests/module_python.rs`, `tests/module_python_versions.rs`).
  - `deno` (#1086, unreleased, on main; GitHub only): Deno from `denoland/setup-deno` pinned to a commit. The version is
    `version:`, else the nearest pin in `path` or a folder above it (`.dvmrc` first in each folder, then the `deno`
    line of `.tool-versions`), else loading fails (`deno/version.rs`); `deno.json`'s `version` is the package's and
    isn't read. An exact release or a line (`2`, `2.x`, `2.1`, `2.1.x`, maybe with `v`) is accepted; channels, commits,
    operator ranges, `2.X` and `2.*` are refused, as are a `.dvmrc` with more than one word and a `deno` line with
    fallbacks or a comment (setup-deno would read those differently). A line is a floating pin (`floating/deno.rs`,
    toolchain `deno`): the hash resolves it to the newest stable release in `https://dl.deno.land/versions.json`
    (setup-deno's list; prereleases skipped), and setup-deno installs that release from the hash step's
    `deno_release_<digest of path>` output, else the pin as written. No stable match, or a failed fetch, hashes a value
    used once, so the job runs; an older release is never taken. The pin files, `deno.lock`, `deno.json` and
    `deno.jsonc` are inputs. `DENO_DIR` is under `$RUNNER_TEMP`, keyed by the OS, the architecture, the Deno that runs
    and `deno.lock` (else the config files in `path`); with none of them there's no cache, rather than a key every
    branch shares. It's saved after the job's steps on a miss by a recording trigger, as go's caches are. No OS
    condition: Deno and setup-deno support Linux, macOS and Windows. `tests/module_deno.rs` runs it in mockci.
  - `go` (unreleased, on main; GitHub only; #448): Go from `actions/setup-go` pinned to a commit, with its own cache
    off; `go mod download` (`install`); and `GOMODCACHE` and `GOCACHE` cached together. Go's version comes from
    `version:`, else `.go-version` in `path` or the nearest folder above it, else the `toolchain` line, else the `go`
    line, of `go.work` when one is in `path` or above it (workspace mode), otherwise of `go.mod`
    (`src/modules/go/version.rs`, `gomod.rs`). setup-go sets `GOTOOLCHAIN=local`, so a version older than the manifest's
    `go` line is refused at load. A line (`1.23`, `1.23.x`) floats (`src/hashing/floating/go.rs`): the hash resolves it
    to the newest stable release in `https://go.dev/dl/?mode=json&include=all` (`CIGEN_GO_RELEASES_URL`, a whole URL,
    through `fetch::fetch_url`), the planner records it under `go:<spec>`, and setup-go installs it (output
    `go_release_<digest>`, with `go-version-file` only when that's empty). Replay hashes it by name (the list has no
    dates); prereleases are refused. setup-go gets a `.go-version` as `go-version-file` only when the file is the
    version alone (it reads the file whole). `go.mod` and `go.work` are split into tokens as the go command's lexer
    splits them (`gomod.rs`, `lex.rs`: `(` and `)` are tokens wherever they are, so `replace(` opens a block; `//`
    comments; quoted strings). Inputs: `go.mod`, `go.sum` and `vendor/modules.txt` in `path`; `go.work`, `go.work.sum`
    and `.go-version` in `path` and above; and the `go.mod` and `go.sum` of each `use` folder and local `replace` target
    of `go.work` and the main modules (one outside the repository is an error); never their `.go` files or the packages
    under `vendor/`. A folder reached through tracked symbolic links resolves to where they lead, each link an input
    (`links.rs`, the node module's walk); a link out of the repository is an error, and so is a `path` that is or is
    inside a link. `GOWORK` in an `env:` every step of the job runs with (`Context::env`, `modules::job_env`: the job's,
    and the `github:` blocks' of the job, its workflow and the top level, not a step's; `go/env.rs`): `off` turns
    workspace mode off, `${{ github.workspace }}/<path>` names the workspace file (with its `.sum` and
    `vendor/modules.txt`), anything else is an error. `GOWORK` is in the inputs' wrapper `PATHS` (`wrappers/kinds.rs`
    `REFUSED`), so any other setting (one step's `env:`, one command, `export`, `$GITHUB_ENV`, a job without the module,
    `off` and `auto` too) is used once; the values the module resolved are accepted in `env:` blocks
    (`modules::resolved_env`, `Walk::env_vars`). `GOENV` and `GOFLAGS=-modfile=` in the checkout are used once by the
    same rules, and `go … -modfile` on the command line by the strict grammar (`Why::GoModfile`). The cache key covers
    the OS, architecture, the Go that runs and the `go.sum` files (`path`'s, `go.work.sum` and the workspace modules');
    unlike python's, the save is an `after` step, since `GOCACHE` fills only while the job's own steps build, on a miss,
    on success and only under a recording event. Before the job's steps (after the restore, or with `cache: false`,
    against Go's default cache, which a self-hosted runner keeps), `GOFLAGS= GOWORK=off go clean -testcache` expires
    earlier `go test` results (the go command writes `testexpire.txt` in `GOCACHE`; results saved before it are
    ignored), unless `test_cache: true`, so a test that depends on what the test cache doesn't track runs again
    (`integration_tests/module_go`, `tests/module_go.rs`, `tests/module_go_versions.rs`, `tests/module_go_inputs.rs`;
    mockci can't cache `$RUNNER_TEMP`, so the end-to-end tests run with `cache: false` and the unit tests check the
    cache steps).
  - `java` (unreleased, on main; Maven only): a JDK from `actions/setup-java` pinned to a commit, and Maven's local
    repository (`~/.m2/repository`) and wrapper download (`~/.m2/wrapper/dists`) cached by cigen. The version comes from
    `version:`, else `.java-version`, `.tool-versions` (`java` line) or `.sdkmanrc` (`java=` line) in `path` or the
    nearest folder above that has one; files that disagree, and a `version:` that disagrees with them, are errors naming
    each file. An asdf vendor or SDKMAN suffix names the distribution, by setup-java v6.3.0's maps
    (`src/modules/java/version.rs`, `distributions.rs`). A loose Temurin version (`21`, `21.0`, `21.0.5`) floats
    (`src/hashing/floating/java.rs`): the hash resolves it to the newest GA release in the Adoptium API's
    `release_versions` for that feature (`CIGEN_TEMURIN_RELEASES_URL`; a `file://` directory of `<feature>.json` in
    tests), the planner records it under `temurin:<spec>`, and setup-java installs the API's `semver` for it (output
    `java_release_<digest>`). Other distributions need at least `major.minor.patch`, hashed as written; ranges,
    `latest`, early access and `1.8` are refused. setup-java gets the version, never the file; with the cache, its JDK
    cache is on and `cache-read-only` outside `save_branch`'s condition. The repository cache's key is the OS, the
    architecture and `hashFiles` of every `pom.xml`, `.mvn/wrapper/maven-wrapper.properties` and `.mvn/extensions.xml`
    under `path` (setup-java's Maven key files), plus the parent poms and `.mvn/extensions.xml` above `path`, with a
    fallback to the newest for the OS and architecture. Each pom's own `groupId:artifactId` (`src/modules/java/pom.rs`:
    the root pom's and every module's, through `<modules>`, `<subprojects>` and profiles', a pom without a `<groupId>`
    taking its `<parent>`'s), never a whole group, plus each of `exclude_groups`, is removed after the restore and
    before the save, so a restored SNAPSHOT of a sibling module never stands in for the commit's and a dependency that
    shares the project's groupId stays cached. The same step removes every `*-SNAPSHOT` folder, `*.lastUpdated` and
    `resolver-status.properties`, since Maven rechecks a SNAPSHOT or a range only daily. `_remote.repositories` stays,
    so a cached artifact is served only by the repository it came from. The clean-up lists one folder per pom (Keycloak's
    is about 10 KB), so on GitHub the module marks both steps `cigen-shared-script: java-clean`
    (`generated::SHARED_STEP_KEY`) and the provider runs them from one script,
    `.github/cigen/steps/java-clean-<digest of the command>.sh` (`plugins/provider-github/src/step_scripts.rs`): a new
    module is a new script and a new step line, and the job's hash covers the list through the module's expansion as
    before. The script starts with `set -e`, as the inline step ran under `bash -e`, so an `rm` that fails fails the
    step before the save (`tests/shared_script_checks.rs`). On a GitHub runner outside a container, where the job reads
    the shared files, the module's eight steps run through two local composite actions instead,
    `.github/cigen/java-restore` and `java-save` (`src/modules/java/actions.rs`): fixed files whose content depends only
    on cigen's version, with what varies by job as inputs (version, distribution, the `hashFiles` of each key's files,
    the clean-up script's path, `save-branch`, `required: false` with no `default:` so prettier leaves them alone,
    `tests/skip_actions_format.rs`). `java-restore` decides once whether the run saves, under the same rule as the
    inline step, and `java-save` reads its outputs as one JSON input. The module expands to both forms, each step marked
    `cigen-form` (`generated::FORM_KEY`: `inline`, or `shared <digest of both files>`), and the provider keeps one
    (`step_scripts::place`). The digest is in the expansion, so in the job's modules digest and hash, the same in
    `cigen hash`, plan, explain and the planner: an action that does something else reruns the job
    (`src/modules/java/tests/actions.rs`). A container job, whose image may have no bash for the actions' `shell: bash`
    steps, carries the inline steps. With a 183-folder reactor, a one-job workflow is about 6 KB with the shared script
    against about 22 KB inline (`tests/module_java_shared_clean.rs`).
    The job's hash covers its steps, not the files they run, so each job checks the SHA-256 of the files under
    `.github/cigen/` its steps name in one step right after its checkout (`plugins/provider-github/src/shared_files.rs`,
    the plan job's too): `sha256sum -c`, or `shasum -a 256 -c` where there's none, reading the list from stdin, so
    BusyBox works. A missing or hand-edited file, or a runner with neither tool, fails that step before any shared file
    runs, and the tool names the file (`tests/shared_script_checks.rs`, `shared_files_tests.rs`). `skip-end` is left
    out (`COVERED_BY_SKIP_START`): `skip-start`'s hash step compares both actions with the workflow's digest and fails
    the job before `skip-end` runs. `skip-start` is checked, since it guards itself only from its own text. Its install
    step checks `install.sh`'s SHA-256 before it runs it (`skip/actions/files.rs`), because the cigen `install.sh`
    installs computes the hash and decides the skip, so a job that runs `install.sh` only through `skip-start` leaves
    it out of its own check (`tests/skip_actions_e2e.rs`). A planned job that neither looks up its own pass (a planned
    matrix's entries do) nor saves its own record leaves `install.sh` to the plan job's check: the plan job checks it
    before its cigen decides any skip, and the gate records no pass when `cigen_plan` failed (`planner/gate_records.rs`,
    `tests/planned_install_unchecked.rs`), since each job's hash then came with no plan to `--expect`. The check costs
    about 300 bytes in a skip job that runs nothing else from `.github/cigen/`: a 200-job workflow grew from 196 KB to
    about 259 KB (`tests/workflow_size.rs`).
    A step runs a shared script rather than its text only when the line that runs it, plus its line in the check, is
    shorter (`scripts::shared_is_smaller`).
    A repository with two configs never deletes a `java-clean-*` script while another config's workflow exists
    (`orphans()`), so old ones build up there until removed by hand. A job that can't read the shared files (a
    `checkout:` that may move them, or a runner cigen can't resolve) runs it inline; Windows reads them
    (`.github/cigen/.gitattributes` holds them LF). The key on a job's own step is refused as no GitHub step key
    (`tests/module_java_shared_clean.rs`). A groupId or artifactId from a property the pom or a parent pom in the
    project (by `<relativePath>`) defines
    literally is read in (`properties.rs`); one defined nowhere in the project, a module path from a property, a
    missing module pom, or XML the small reader (`read.rs`) can't follow is an error, never a guess. One read of the
    project parses each pom once, parents included (`poms.rs`), and inside a snapshot the project is read once for
    every job that lists the module (`src/modules/java/tests/scaling.rs` counts the parses). Keycloak (185
    poms, 183 in its module tree) reads cleanly and removes 183 artifact folders: its `${ee.maven.groupId}` entries are
    dependencies, which never count. The saves are `after` steps (Maven downloads during the job's steps) under
    `save_branch`'s condition when the restore missed. That condition is written once per job, on the module's first
    step (`java_save`, `echo save=true >> "$GITHUB_OUTPUT"`), and setup-java's `cache-read-only`, the clean-up before
    saving and both saves read its output: a step output, since a step's code can rewrite the job's environment
    (`$GITHUB_ENV`) but never another step's outputs. Each save's key is its restore's `cache-primary-key`
    (`tests/module_java_save.rs`). CircleCI: the image provides the JDK, and the version is still
    required so the config generates for GitHub too; a step writes the key files' `cksum` list to
    `/tmp/cigen/java[/<path>]/maven-key`, and each branch saves under its own name and restores its own or
    `save_branch`'s, as the ruby module does. Inputs: every `pom.xml` under `path` and each module pom by name, each
    parent pom in the repository on a `<relativePath>` chain, `.mvn/**` in `path` and every folder above it (Maven
    reads the nearest `.mvn`), a settings or toolchains file `.mvn/maven.config` names (`mvn.rs`), `mvnw` and
    `mvnw.cmd` in `path`, and the version files in `path` and above it (`integration_tests/module_java`,
    `tests/module_java.rs`, `tests/module_java_paths.rs`, `tests/module_java_circleci.rs`). Not read yet: subprojects
    Maven 4 infers from folders (model 4.1.0, `pom` packaging and no `<subprojects>`), so a child module found that way
    isn't removed from the cache, which matters for a build with `-pl` and without `-am`. Gradle and sbt aren't
    covered yet.
- **Runner speedups** (`runner_speedups:`, `src/schema/runner_speedups.rs`,
  `plugins/provider-github/src/job/runner_speedups.rs`, unreleased, GitHub only): ideas from
  lockyer-labs/github-actions-hacks (MIT). The top level, a workflow and a job each set `false` or a mapping of
  `nodiscard`, `git`, `apt`, `docker` and `docker_ram_disk`, resolved key by key (`ResolvedSpeedups::resolve`, in
  `orchestrator/convert.rs`, proto `RunnerSpeedups`, field 40). The first step of a GitHub job, after the platform check
  and before the checkout, runs `eval "$CIGEN_SPEEDUPS"` under `if: runner.environment == 'github-hosted'`, with
  `continue-on-error`; the script is in the workflow's `env:` once (`workflow.rs`), on one line because GitHub prints
  the workflow's `env:` in every step's log, starts with `set +e` and returns on anything but Linux. A runner without
  `/etc/docker/daemon.json` (ubuntu-24.04) gets one for the RAM disk. `CIGEN_SPEEDUPS_OFF` names the speedups a job turned off; `CIGEN_SPEEDUPS_DOCKER` (`metacopy`
  or a RAM disk's tmpfs size) asks for the Docker restart, given only to a job that has no `services:` (a restart stops
  them, #704) and whose steps use Docker (a `run:` naming `docker`, a `docker/` action) or whose own setting sets
  `docker: true` or `docker_ram_disk` (proto `docker_own`). `src/config/runner_speedups.rs` refuses a `docker_ram_disk`
  that isn't a tmpfs size, or is zero, at every level (`invalid_runner_speedups`). A job whose own setting asks for
  Docker and gets no restart (services, a container, not Linux) is warned about (`runner_speedups_docker`). In a job with a
  skip check, `runner_speedups::split` moves the restart into a step of its own, "Speed up Docker", after the check
  (`skip-start` or the inline steps), under the speedups `if:` and the check's run condition, so a job that skips never
  pays for it; the first step then carries the rest (none, when the rest is turned off). No step for a `container:` job or one whose labels are all macOS or Windows. The
  setting is in no job's hash (`job_json::hashed_json` drops it, the workflow's is blanked in `hasher.rs`), so it never
  reruns a job. mockci's `runner.environment` is `self-hosted`, so it never runs the step. About 160 bytes a job, plus the
  script once (about 1 KB): `tests/workflow_size.rs` and `workflow_size_queue.rs` hold the limits (194 plain jobs; 207
  without the step. Planned jobs, since the gate records them in one step: 163 with a merge queue, 174 without). Measured in cigen-dev/runner-speedups-probe run
  48871060637; the generated step checked on GitHub's runners in run 48877493696 (branch `real-step`: settings applied,
  metacopy and the RAM disk in Docker jobs, a job's `services:` left running). Tested by `tests/runner_speedups.rs` (the step's place, each level
  turning it off, no hash change, the refusals, a job that still skips in mockci), `tests/runner_speedups_docker.rs`
  (the Docker step's place and condition) and the provider's `job/runner_speedups/tests.rs`.
- **Job graph** (`src/orchestrator/dag.rs`): dependency resolution and matrix expansion, with job names both providers
  accept (`src/orchestrator/job_names.rs`). A matrix instance's name of 100 characters or more, which GitHub refuses
  in a job id, is shortened in `job_instances` to at most 85 (its first 74 characters, `-` and 10 hex digits of the
  whole name's SHA-256, `job_names::fit`, #1100), and so is a paired `needs:`/`after:` entry, so every reader of the
  instance gets the same id; a clash with another name is the usual error, naming both entries. provider-github
  fails generate on any job id GitHub would refuse (`plugins/provider-github/src/job_ids.rs`): a job without a matrix
  whose name is too long, or a stand-in `cigen_skipped_<id>` past 99 characters. Tested by `tests/long_job_ids.rs`.
  A cigen `matrix:` of keys may have `exclude` entries (#457,
  `src/schema/job/matrix.rs`, `JobMatrix::Filtered`): a combination whose keys all have an entry's values is no
  instance, and the rest keep their names and hashes; a job that needs the matrix job hashes its kept instances, so its
  hash moves when `exclude` changes. Loading refuses an entry naming a key or value the matrix doesn't
  have, an empty entry, an unquoted number with a fraction, an `exclude` that leaves nothing, a key whose value isn't a
  list, and `include` (not supported: list the entries instead), each saying which (`tests/matrix_exclude.rs`). An
  entry matches by each value's text, exactly (GitHub ignores case and compares kinds as numbers). Each instance of a
  cigen `matrix:` job gets its entry's values wherever the job says `${{ matrix.<key> }}` (steps, module parameters,
  `image`, `env`, `inputs`, `services`, provider
  blocks; `src/orchestrator/matrix.rs`). Inside an expression (in `${{ }}`, or an `if:` without it, which GitHub
  reads as one) `matrix.<key>` becomes the value as a literal, a string quoted and a boolean or integer bare
  (`src/orchestrator/matrix_expr.rs`). A condition is a step's `if:` or the job's `github: { if: }`; in one, a
  `${{ matrix.<key> }}` with other text around it is an error. A command
  whose steps read the matrix is inlined into each instance and given its values; one that declares parameters and
  reads the matrix (steps or defaults) is an error (`src/orchestrator/matrix_commands.rs`). Matrix values keep their
  YAML type (`MatrixScalar`: a boolean or integer goes into an expression bare, a string quoted); a number with a
  fraction, a plain value YAML reads as something else (`0x10`, `+5`, `True`, `~`, empty, also through an alias;
  checked in the config's text by `src/config/matrix_values.rs`), or a value with `${{` or `}}`, is an error. An
  unknown key, or a read other than `matrix.<key>` (`toJSON(matrix)`, `matrix['os']`), is an error: no `matrix.`
  reference reaches a generated job, which has no provider matrix to read.
  Config loading checks a matrix job's modules once per instance, and a job with both a cigen `matrix:` and a GitHub
  `strategy` is an error.
- **GitHub expressions:** every place cigen finds one ends it at the first `}}` outside a string literal
  (`cigen::github_expr`: `expressions`, `closing`, `whole_expression`), so a `}}` in a literal (`format('{0}}}', x)`)
  never cuts it short: the image and runner-label fills, replay's push conditions, and the `after` checks' reads and
  cache keys (where an unclosed `${{` runs to the end of the key). `cigen generate` refuses an `if:`, a step's or a
  job's, with text outside its `${{ }}` (`${{ a }} && ${{ b }}`, `success() || ${{ y }}`, an unclosed `${{`):
  GitHub reads it as a non-empty string, which is always true (`github_expr::check_condition`, called from
  `plugins/provider-github/src/user_steps.rs` and `steps.rs::check_job_condition`). So a condition cigen combines
  with its skip or plan is one whole `${{ }}`, unwrapped, or none.
- **Providers** run as separate binaries spawned over a length-prefixed protobuf stdio protocol (`proto/plugin.proto`,
  `src/plugin/`), with the config converted to protobuf in `src/orchestrator/convert.rs`:
  - `plugins/provider-github`: GitHub Actions workflows. Every checkout it generates (each job's and the planner's; the
    gate checks nothing out) sets `persist-credentials: false` unless the job's `checkout:` sets it
    (`setup.rs`, `checkout_options`), so the token isn't left in `.git/config` for later steps
    (`tests/checkout_credentials.rs` checks every fixture workflow). The core decides which jobs get a skip flow
    (`src/skip_flow.rs`, sent as `JobDefinition.skip_flow`): a job with `inputs`, and no `checkout:` option that keeps its hash from reading this commit's files (`src/checkout_options.rs`: `ref`, `path`, `repository`, `github-server-url`, `sparse-checkout`, an unknown option, or an expression in an option that may change the files; `submodules` isn't one, as the job's hash reads every submodule's pin; an `actions/checkout` step in its steps counts too, its name matched in any case; a fork, a wrapper or a `run: git checkout` isn't seen), whose needs (as generated, a stage's included) all have a skip flow too, transitively (a need on the `cigen_install` job doesn't count, and a CircleCI `type: approval` job is looked through to its own needs), except the `cigen_install` job itself: a need with no inputs runs on every commit, so a dependent's own hash can't tell whether what it uses changed; `cigen generate` warns once per such no-inputs job (`no_inputs_need`, `src/skip_flow/no_inputs.rs`) with how many jobs with `inputs` it keeps from skipping. A job with `always_run: true` (`src/schema/job.rs`, #35) gets no skip flow (`AlwaysRuns::Configured`, sent as `JobDefinition.always_run` too), but the jobs that need it keep theirs: it still has a hash, which leaves `always_run` out (`hashed_json` in `src/hashing/hasher.rs`); with no skip flow it records no pass, the planner leaves it out ("it sets `always_run`") and runs its `needs`, and CircleCI's setup job never looks it up; `cigen validate` refuses it on a step or on a job without `inputs` (`misplaced_always_run`, `src/config/always_run.rs`), and a list of branches (planned) at the key, saying to use `true`. On CircleCI, a job whose `circleci:` block names a Windows executor (a `windows.*` `resource_class`, a `machine` image with `windows` in it, an executor from the `circleci/windows` orb, or one of the config's `executors:` that says so; a pipeline parameter, `<< … >>`, in any of them counts too) gets no skip flow (`AlwaysRuns::CircleciWindows`, `src/skip_flow/circleci_windows.rs`, #300): the Linux setup job hashes LF text while the job checks out CRLF, so a line-ending change would skip it. The jobs that need it get none either, and `cigen generate` warns once per such job (`circleci_windows_executor`), with how many jobs with `inputs` it keeps from skipping. Another orb's executors and a self-hosted runner's resource class (`namespace/name`) count as Linux, so a Windows machine behind one can still skip on a line-ending change. `cigen replay` asks the same function. `cigen generate` and `cigen validate` warn once per job (a matrix job once, by its config id) whose steps add `**` to its inputs (`step_hashes_every_file`, `src/hashing/every_file.rs`, #917): the step, from `Derived::step_patterns`, its reason, and how many jobs take the job's hash in, directly or through others (`never_skips::needed_jobs`, `needs` and `after`). Hashing doesn't change. `cigen validate` warns about each job without `inputs` in a workflow where other jobs have `inputs` and no `always_run` (`job_without_inputs`, `src/skip_flow/without_inputs.rs`, #949), leaving out a job with `skip: false` (taken out of the job before it's read, after its templates merge, and kept as `Job::skip_false`, `src/config/skip_false.rs`; refused on a job with `inputs`; it changes nothing generated), the `cigen_install` job, CircleCI approval jobs, GitHub reusable workflow callers and `after_all: finished` jobs. `cigen validate` warns about every job that can never skip (`job_never_skips`, `src/hashing/never_skips.rs`, #389): one with no skip flow for a reason the config can change (any `AlwaysRuns` but no inputs, `always_run`, the `cigen_install` job and an unsupported provider), with the reason `explain` gives (for a step cigen can't place, the steps and words that set it off, each directory word with the line holding it, as `generate` says: `orchestrator::unplaced_why`, #430), and one whose hash, or a needed job's, holds a value used once (`JobHash.used_once`, noted in `hasher/floating_pins.rs` from `floating::used_once_count`, carried up from needed jobs, matrix ones included; pins resolve to fixed values, so only what cigen can't hash at all counts; a matrix job by its first entry), each with a fix line; every value used once is named, and a job that holds them only through its `hashed_needs` names the need instead. `cigen validate` also warns (`needs_force_runs`, `src/planning/forced_needs.rs`, #557) about a job the GitHub planner leaves out, other than one whose `if` runs only on failure or cancellation, that `needs` planned jobs outside its `after` and `restores`: the planner runs every job a running job needs, so they never skip. On CircleCI (#1077, unreleased, on main, `circleci_forcing`) the same warning names a job without a skip flow, other than an approval, that `needs` jobs with one outside its `after` and restored needs and takes nothing from them (`tests/circleci_forced_needs_warning.rs`). A job whose own steps, before modules add theirs, restore a cache or attach a workspace gets none (#1097, `after_checks::restores_own`), and so does one whose project commands do, at any depth (unreleased, on main, through `inputs::commands::commands_used`): cigen can't tell what such a step reads. The advice names both ways out: `after` when the job takes nothing, or the need's `artifacts` when it takes files the need makes. Each need is sorted by `orchestrator::after_checks::consumption`, the refusals `after` would give: one with none is named with the advice to move it to `after`; one refused only for a read of every need (`toJSON(needs)`, `needs.*`, `needs[expr]`) is named with the advice to require `cigen_gate` instead (an alls-green gate); one it reads by name, downloads the artifacts of or restores the caches of is left out, and so is one `consumption` can't find. `cigen explain` on a planned job adds a line naming the jobs that make it run (`forced_by` in `--format json`). `cigen replay` counts a run whose hash holds a value used once as always running, with that reason, in every mode (an image or action tag gives its own reason only where replay counts tags as running), so such a job is `always_runs: true` (`tests/never_skips.rs`). Generating warns (`GITHUB_ARTIFACT_FROM_SKIPPING_JOB`, `plugins/provider-github/src/artifacts.rs`) about a job with an `actions/download-artifact` step whose need, directly or not, has a skip flow and that the planner doesn't plan (`skip: in_job`, or a job it leaves out): it uploads nothing when it skips (a GitHub matrix it plans as one unit runs every entry in full whenever a downloader runs, #608, so it doesn't warn); a download in a script goes unseen. A download that names a fixed artifact (a non-empty name: `name: ''`, a null or a blank downloads every artifact and passes on none) with no `if`, `continue-on-error` or other option fails when the artifact is missing, so it needs nothing more (`cigen::planning::may_pass_on_nothing`, `src/planning/downloads.rs`); a job with a step cigen expands (a command, a `parallel:` group) may pass on nothing, since a download in it isn't checked there. A download through another action, or an upload in a script, goes unseen. A job with any other download records only when each of those jobs ran its steps (`src/planning/producers.rs`, which `plugins/provider-github/src/producers.rs` calls): one that may upload (any action but `actions/checkout`, `actions/download-artifact`, `actions/cache*` and `actions/setup-*`, or a command) outputs `cigen_ran` (its skip condition) when a downloader reads it, the gate requires `needs.<job>.outputs.cigen_ran == 'true'` for a planned downloader (`Planning::needs_passed`), and an in-job downloader's record and save steps require it of its direct needs (`producers::guard_record`). One it can't read (a GitHub matrix, or a producer reached only through another job for an in-job downloader) means it never records (known problem 51), and the gate writes no record step for it (`Planning::records`). On GitHub Actions `cigen hash` and `cigen plan` check the checkout first (`src/checkout_guard.rs`, #32): `HEAD` must be `$GITHUB_SHA`, no tracked file may be marked assume-unchanged or skip-worktree (`git ls-files -v`), and none may differ (`git status --porcelain --untracked-files=no`); its git runs through `crate::git::command`, so a container job's checkout owned by another user passes and an inherited `GIT_DIR` or `GIT_WORK_TREE` is ignored; a submodule with `ignore = all` in `.gitmodules` isn't checked; otherwise the hash takes a value used once (`FloatingPin::unhashable`), so the job runs with a warning, and `--expect` stays quiet; the GitHub planner checks first and plans no job (`unplanned-checkout-not-the-commit`, as with a non-Linux planner). It's on only in those two commands and only with `GITHUB_ACTIONS=true`; tests drop inherited `GITHUB_*` (`support::inherited_to_drop`) so a run inside Actions doesn't trip it (`tests/checkout_guard.rs`, every trigger mockci runs, in both modes). In a skip flow `cigen hash`
    computes the job hash (named by its config id, `JobDefinition.config_id`: a job in a subdirectory, `build/test`,
    is generated as `test` or `build_test`, and `cigen_install` finds its job the same way), an exact-key `actions/cache` restore finds a marker, the remaining steps are skipped on a
    hit, and a marker is recorded on success. Every run step it generates says `shell: bash`, and so do module run steps
    on GitHub (`expand_for` in `src/modules/expand/github.rs`), for Windows runners, whose default shell is PowerShell
    (#45: on Windows the install step installs the `pc-windows-msvc` release, Arm from a `uname -s` ending in
    `-ARM64`, and the planner leaves Windows jobs that aren't on a GitHub-hosted image to check their own pass), except in a container job
    (`Job::runs_in_github_container`, also deciding the provider's `container:`), whose steps run with the container's
    `sh` (or the workflow's `defaults.run.shell`), as `shell: bash` fails in an image without bash, so those steps are
    POSIX `sh` (#345: the hash step said `set -euo pipefail` through 0.2.1, which a dash older than Debian's 0.5.12-7
    refuses; `tests/posix_steps.rs` scans every generated workflow, CircleCI config and `.github/cigen/` script for
    bash-only syntax). When a job or its workflow sets `defaults.run.working-directory`, every `run:` step cigen generates gets `working-directory: ${{ github.workspace }}`
    (`working_directory.rs`), so it still finds the config and the markers; the user's steps keep the default. A job
    with GitHub's own matrix (`github: { strategy }`) passes each
    entry to `cigen hash --matrix`, so entries get separate keys. Under the planner, such a job is planned as one unit:
    the planner looks it up under its hash without an entry (`cigen hash --job` alone), which covers the `strategy` block
    as written and its needs, and each entry's hash step also writes that unit hash (`--unit-output`, compared with the
    plan by `--expect-unit`), which the gate records only when the job's result is `success` (the guard: its "Check the
    jobs' results" step runs after the record steps, `tests/github_matrix_planned_alone.rs`) and no entry wrote
    `cigen_unchecked=true`. The entries' outputs merge, one entry's value standing whatever the others wrote, so
    `cigen_passed` is `true` once any entry passed; an entry of a job with modules or action refs whose
    `cigen check-toolchains` fails writes `cigen_unchecked` (`planner::UNCHECKED`, never any other value), and the unit
    isn't recorded (`tests/github_matrix_planned_checked.rs`). An entry of a matrix whose plan resolves action refs, with
    or without modules, checks them before its in-job record too (`build_skip_flow`'s `checked`): it hashes with the
    plan's commits, so otherwise it would save its own pass under a commit it didn't run and skip on it once the plan
    runs the matrix again (`tests/github_matrix_planned_refs.rs`). "Re-run failed jobs" keeps the outputs of the
    entries it doesn't re-run (probe run 47933865506, attempt 2), so a `cigen_unchecked` from attempt 1 still stands. The unit hash has a domain
    of its own, the job's digest mixed with `matrix-unit` (`hashing::matrix::unit_hash`), so it never equals an entry's
    hash or the same job's without a matrix: the pass store's keys (`cigen/<scheme>/<generation>/<job>/<hash>`) have no
    room for a namespace. Its entries keep their in-job skip flow, so a job the plan runs (a dependent runs, or an entry
    failed last time) skips the steps of each entry with a pass (`tests/github_matrix_planned.rs`), except when a job
    that may download from it runs: one with an `actions/download-artifact` step or a command step that needs it,
    directly or not. Then each entry runs its steps, since a skipped entry uploads nothing (#608,
    `job::flow::no_downloader_runs`, `tests/planned_matrix_producer.rs`); a matrix that may upload nothing looks up as
    before. An instance of a cigen `matrix:` job passes its own
    entry (`JobDefinition.matrix_entry`), and `cigen hash --matrix` hashes the job as that instance runs it
    (`src/hashing/matrix.rs`), so changing one entry reruns only that instance. A job that needs a matrix job hashes
    each of its instances the same way, folded in by instance name, so it reruns when any one of them does. Generated `cigen` commands pass `--config` only
    when the config isn't `cigen.yml` or `.cigen/`, and the workflow header names the config and the `cigen generate`
    command. A workflow without `on:` runs on `merge_group`, `pull_request` and pushes to `main`; a merge queue
    waits for its required checks, which report only on `merge_group`. A workflow's `triggers:` (#36,
    `src/config/triggers.rs`) is lowered into its `github:` block's `on:` when the config loads (an `on:` there too is
    an error): `pushes` and `tags` to `push.branches`/`tags`, `pull_requests` to `pull_request` (with base branches)
    and `merge_group`, `schedules` to `schedule` crons, `manual` to `workflow_dispatch`. Patterns are checked with
    `crates/filterpattern`. `pull_requests` gives `merge_group` the same base branches. A `skip: planner` workflow whose triggers take pushes or tags and leave out pull requests gets a
    `gate_without_pull_requests` warning from `validate` and `generate`. A scheduled run never skips, and still
    records its pass.
    - With `act: { node: true }` (`schema::ActConfig`, sent as `CigenSchema.act_node`), a job that skips on
      its inputs (the skip cache), downloads an artifact, or uses one of eight fixed `actions/*` actions
      (`steps::is_node_action`; any other JavaScript action isn't seen) gets a step, `if: env.ACT == 'true'`, that
      installs Debian's `nodejs` when there's no `node`; without it, no step (`tests/act_node_runtime.rs`, #34).
      cigen's own `.cigen` sets it.
    - The install script, the script that prepares an install job's `cigen-bin`, the record step's script and act's
      Node step run from files `cigen generate` writes beside the workflows (`.github/cigen/install.sh`, `prepare.sh`,
      `record.sh`, `act-node.sh`; `plugins/provider-github/src/scripts.rs`), each written only when a step runs it, so
      each step is one line. Each script starts with `#!/bin/sh` (steps run it with `sh`; the shebang is for
      shellcheck's SC2148), checked by `tests/generated_scripts.rs`. cigen's runner state is out of the checkout (#318, `plugins/provider-github/src/state_paths.rs`, one helper for every
      path): pass markers under `~/.cache/cigen/skip-cache/<job>` in the in-job restore, record and save steps, the
      planner's lookups and the gate's records alike (actions/cache's version hashes the `path:` string as written, a
      container job's `runner.temp` is another string than the planner's, and `@actions/glob` refuses `..`, so `~`,
      which the cache action expands with `os.homedir()` and a step with `$HOME`; a job container's `HOME` is
      `/github/home`, new each job); the file-hash cache (`--cache`) and an install job's `cigen-bin` (downloaded to
      `${{ runner.temp }}/cigen/bin`, which the runner translates for a container job) under `$RUNNER_TEMP/cigen`,
      emptied every job. The file-hash cache keys each file by its absolute path under the checkout
      (`HashCache::key`, `src/hashing/files/cache.rs`), so a cache two checkouts share (the `/tmp` fallback) never gives one
      checkout's digest to the other's file of the same path, size and mtime (`tests/hash_cache_shared.rs`). An entry
      holds the file's size, nanosecond mtime and, on Unix, ctime and inode, and the mode and attributes its digest was
      computed under (`salt`: a `.gitattributes` change leaves the file's signature as it was). A file changed in the
      tick it was hashed in
      keeps all of those, so the cache never keeps an entry whose file's mtime or ctime is within a second
      (`RACY_WINDOW_NS`) of the run's start, read from the filesystems' own clocks (the mtime of a file made at load in the
      cache's directory and in the checkout's git directory, the earlier of the two, `cache/clock.rs`: a cache on an
      NFS or SMB home, or a checkout on 9p or virtiofs, can run seconds apart; neither writable means the wall clock,
      with a debug note), and at
      load drops an entry not older than the earlier of the cache file's mtime and the run's start by the same window, so a later save can't carry such an entry
      forward (#394, and the review of #396: a same-size change checked out in the same second kept the old digest 19 of
      20 times; a change in the tick of hashing, 13 of 20; carried forward by another job's save, 18 of 20). The second
      covers a checkout on a filesystem with coarser timestamps than the cache's (whole seconds); one coarser still
      (FAT's two seconds) is not covered. A file just checked out is hashed again on the next run, and kept once
      settled. On Windows, with no ctime, a same-size change with its mtime put back keeps its digest. The cache is written to a
      temporary file and renamed into place (removed if the save fails), compactly through a buffer. The file carries a format version (`VERSION`), and one that can't be read
      (garbage, cut short, an older cigen's or another version) is an empty one, with a debug note, never an error, and
      a digest that isn't hex is a miss
      (`tests/hash_cache_racy.rs`, `tests/hash_cache_unreadable.rs`). The tests that run the generated hash step in bash
      give it its own `RUNNER_TEMP`, so no test shares the `/tmp` fallback. On a self-hosted runner whose home persists, two repositories or two runs of one job share a
      marker directory: a skip depends only on the cache key hitting, never on the directory's contents, and the record
      step empties the directory before it writes, so a marker left behind can't skip a job; two runs of one job at once
      can lose a record (a rerun, never a false skip). The record step fails soft: a home it can't write warns, records
      nothing and leaves the job green. Nothing is added to `info/exclude`. A job on a runner cigen
      can't resolve, a job (or the planner, under the options its jobs share) whose `checkout:` sets
      `ref`, `repository`, `path`, `github-server-url`, `sparse-checkout`, `filter` or an option cigen doesn't know
      (`skip_actions::checkout_holds_root`), and the planner's gate job get the scripts inline,
      except that the gate, which has no checkout, records every planned job in one step (`gate_records.rs`): each
      job's condition and hash reach it as `CIGEN_HASH_<n>`, empty unless the job passed, a shell function writes the
      marker and gives the hash as the output `hash_<n>`, and the job's save runs only with that output, so a planned
      job adds a variable, a line and a save to the gate. A Windows job runs the scripts from the checkout too: the
      `.github/cigen/.gitattributes` (`* text eol=lf`) that comes with them holds them LF there whatever
      `core.autocrlf` says (`tests/module_java_shared_clean.rs`), so the SHA-256 the job checks matches. Probed in cigen-dev/windows-shared-scripts-probe on
      `windows-latest`, where `core.autocrlf` is `true` from Git's system config, with a 16-module reactor so the
      clean-up is shared: run 49190835339 ran `install.sh`, `record.sh` and the java clean-up from the checkout, the
      clean-up's check passing with Git Bash's `/usr/bin/sha256sum`; run 49190916630, a README change, skipped the job;
      and run 49190996348, with the clean-up script edited by hand, failed at its check. With the java actions and
      one check per job: run 49222819512 ran the job through `java-restore` and `java-save` (the restore hit the key
      the inline steps saved under), run 49223395252, a README change, skipped it, and run 49223635517, with
      `java-restore/action.yml` edited by hand, failed at `Check cigen's files` before any other step. A planned
      workflow of 100 jobs (99 Linux, one Windows) in the same repository passed its gate, whose `format()` takes one
      argument a job (run 49222819461), and failed it when one job failed (run 49223635501). It still has the skip
      steps inline rather than the skip actions (`skip_actions::uses_actions`). The install step passes its version, and `install.sh` fails on another (`tests/workflow_size.rs`,
      `install.rs`'s tests). `cigen generate` refuses a workflow over GitHub's 512,000-byte limit on a workflow file
      (`workflow_too_large`, pointing at `.cigen/workflows/<name>`, with `cigen generate --format json`, not validate,
      as the way to get it as data; measured on 5 Dec 2026: a one-job workflow padded with comment lines ran at 512,000
      bytes and not at 512,001) and warns `workflow_size` at 90% (`src/workflow_size.rs`, `tests/workflow_size.rs`;
      `tests/github_record_script.rs` checks the record script writes the job's marker and makes the pass): inlined in
      every job, the scripts once took a real
      repository's workflow past the limit. pydantic's CI, ported for `cigen replay`, was over it on main at e420b3ff
      (14 December 2026, #755): one workflow of 97 jobs came to 756,127 bytes, and a split mixed-OS matrix job costs
      about 8 to 10 KB a job. In three workflows, the wheel group (55 jobs, held together by `needs`) came to 544,082.
      With #774 and #781 the wheel group is 476,751 bytes, and the other two are 154,622 and 70,293
      (the port with its triggers fixed and no `persist-credentials` blocks, 15 December 2026). Keycloak's 72-job
      workflow went from 666,974 to 452,542 over the same changes.
    - A job that checks its own pass in the job (not planned; a planned GitHub matrix's entries aside) and whose
      checkout holds the shared files (`cigen::skip_actions::shared_files`, the same rule as the scripts) runs the
      flow through two local composite actions `cigen generate` writes (`src/skip_actions.rs`,
      `plugins/provider-github/src/skip/actions.rs`, #628): `.github/cigen/skip-start/action.yml` (install, hash,
      restore, skip decision; outputs `run`, `job_hash`, `hit` and `hash-outputs`, every hash-step output as JSON) and
      `skip-end/action.yml` (record and save, the record only under a recording event). The job carries `id: cigen`
      `uses: ./.github/cigen/skip-start` with the job's name, the actions' digest, its `cigen hash` arguments as shell
      words (`HashStep::words`, which the action `eval`s), the release to install and its matrix entry, with the
      stated runners in the step's `env:` as the inline hash step's `CIGEN_RUNS_ON_<n>` (a composite action's steps
      get them, and a runner array `toJSON` writes over several lines reaches the hash whole,
      `tests/skip_actions_runners.rs`), then its own steps under
      `steps.cigen.outputs.run != 'false'` (so a failed `skip-start` leaves `failure()` steps to run, as a failed
      inline hash step does), and `uses: ./.github/cigen/skip-end` under
      `success() && steps.cigen.outputs.run != 'false'` plus the conditions the inline record step gets
      (`SkipFlow::recording_steps`). A step that reads `steps.compute_hash.outputs.<x>` (a module's release) reads
      `fromJSON(steps.cigen.outputs.hash-outputs).<x>` instead, and `job_hash` from `steps.cigen`; a user step with
      `id: cigen` is refused. `cigen hash --skip-actions <digest>` reads both files from the current directory, fails
      on a missing file or a digest other than the
      workflow's (a hand edit, or another `cigen generate`'s files), and mixes the digest into the hash
      (`skip_actions::check_and_mix`), so editing an action moves the hash of every job that uses it; `cigen plan`
      mixes in the digest of the files in the project for those jobs, and `cigen explain` notes it. The inner steps
      retain the inline names. A job on Windows, with a checkout option that moves the files, or an entry of a planned
      GitHub matrix carries the six steps inline as before; CircleCI is unchanged. mockci runs composite actions with
      inputs, outputs, `if:`, `id`, expressions and the actions it simulates, fails a step whose local action has no
      `action.yml` (as GitHub does), and reports an action's steps after the step that used it
      (`StepReport::action`; `tests/skip_actions_e2e.rs`). `workflow_too_large` and `workflow_size` say how many bytes
      the skip machinery takes, measured from the text (`src/workflow_size/skip_bytes.rs`), and what to do: split by
      groups of jobs that don't need each other, shrink a matrix, or `always_run: true` on jobs not worth skipping.
    - Jobs with a skip flow get cigen from `cigen_install`. By default (`release`) a step downloads the release that
      generated the workflow (its version is baked in) for the runner's OS and architecture, checks it against the
      release's `.sha256`, and puts it on `PATH`; a checksum mismatch fails the job. `cigen_install: { job: <id> }`
      instead makes every other job in that workflow `need` that job and take cigen from the `cigen-bin` artifact it
      uploads. The job must exist and share a workflow with the jobs that skip. Only a job whose every run is on the
      install job's platform takes it (`cigen::planning::install_job`, which `cigen plan` shares, with
      `cigen::schema::can_run_build`): the same OS, and the same architecture where both runners' labels name one (a
      Depot label reads as the GitHub label it mirrors, and an undocumented `depot-` label is unresolved,
      `src/schema/vendor_labels.rs`); `${{ matrix.<key> }}` in a runner
      is filled in per entry, a nested key included (`matrix.platform.runs-on`), keys ignoring case or indexed
      (`matrix['os']`), a list value becoming that many labels; a map value, a group named by an expression without
      `labels:` (`src/schema/runner_os.rs` `labels`) and any other expression stay unresolved
      (`src/schema/github_matrix.rs`). Matrix entries follow GitHub's `MatrixBuilder`: `exclude` and `include` match
      leaf by leaf with the expression `==`, so a nested object matches partially, strings ignore case and values of
      different kinds compare as numbers (`src/schema/github_matrix/compare.rs`); an include's keys that are the
      matrix's dimensions (told by their text, ignoring case) filter, and a match adds only its other keys, never
      writing over a dimension's value; an added key replaces one that is the same ignoring case and keeps that
      key's casing, as GitHub's case-insensitive dictionaries do. Case is folded as .NET's `OrdinalIgnoreCase` folds it,
      each character by its simple uppercase (the Kelvin sign and `k` stay apart; `ſ` is `S`). A job on another
      platform, or on a runner cigen can't resolve,
      neither needs the install job nor downloads `cigen-bin`, and with `inputs` it's a generate error naming its config
      id. When cigen can't tell the install job's own platform (an expression, or a matrix over several), only Linux
      jobs may have `inputs`.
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
    - A job whose `github:` block has `uses:` calls a reusable workflow (`job/caller.rs`): only its `github:` keys and
      `needs`, no `runs-on`, checkout or steps. The config check (`src/schema/github_job.rs`) refuses steps, inputs and
      the other keys only a job with steps has, and `github:` keys GitHub doesn't allow on a calling job. The reusable
      workflow's file isn't hashed, so a caller always runs (`AlwaysRuns::ReusableCaller` in `src/skip_flow.rs`), and
      so does every job that needs one, directly or through other jobs (`NeedAlwaysRuns`); the planner never plans
      them, and names the caller in the reason. A caller whose `if` decides itself (`failure()`, `always()`) keeps it
      as written, and its needs keep their skip.
    - A job with steps may have in `github:` only the job keys GitHub's workflow syntax reference lists for one
      (`STEPS_JOB_KEYS` in `src/schema/github_job.rs`); any other is `unknown_github_job_key` (#536), since GitHub
      would refuse the whole file. A cigen key there (`checkout`, `inputs`, `image` and the rest) is told to move out,
      and `with` or `secrets` that only a reusable-workflow caller takes (`tests/github_job_keys.rs`). A
      boolean key (`true:`, as a YAML 1.1 tool writes `on:`) in the top-level, a workflow's or a job's `github:` block
      is `boolean_github_key` (#788, `config/github_keys.rs`, `tests/github_boolean_key.rs`): passed through, it left the
      workflow on the default triggers. A
      `github: { needs }` entry starting with `cigen_` (a job cigen adds: the gate, which needs every job, the planner,
      the install job) is `unknown_need` (`github_job::generated_needs`, #578, `tests/github_needs_generated.rs`), as
      the job-level `needs` refuses it; a CircleCI job block's `requires` is refused already (`job_keys.rs`).
    - A container job's `github: { container }` keys other than `image` are merged into the container `image:` gives
      (`job/container.rs`), with or without a `runs-on` of the job's own; a different `image` there is a config error.
    - GitHub's step groups (`parallel:`, `wait:`, `wait-all:`, `cancel:`) pass through, and `background` is a step key.
      The steps of a `parallel:` group are rendered as a job's top-level steps are (cigen's `run: { name, command }`,
      commands); a group inside a group is an error. A `background:` from an expression counts as a background step.
      A skip condition goes on each step of a `parallel:` group and on no wait or cancel step (GitHub refuses `if:`
      there). A job with a background step gets a `wait-all:` step before it records its pass, since a background
      step's failure fails the job only at a wait. mockci simulates step groups and background steps (MOCK_CI.md), and
      `tests/github_background_steps.rs` runs a generated job with them end to end.
  - `plugins/provider-circleci`: CircleCI config with a setup workflow (named `setup`, #1115) and the continuation orb that skips jobs which
    already passed with the same inputs. The orb is `circleci/continuation@2.0.2`, which retries the continue request
    and reads the continued config from a file, so a config of any size up to CircleCI's own limit continues. Its steps keep their state (hashes, passes, flags, the gate's markers, the
    cigen install) under `${MOCKCI_TMP:-/tmp}/cigen`, never `$TMPDIR` (#422): the cache, workspace and `checksum` paths
    that read it name the literal `/tmp`, which no variable moves, and a macOS executor or a job's `environment:` sets
    `TMPDIR` elsewhere. Only mockci sets `MOCKCI_TMP`, to the job's own `/tmp` (`tests/circleci_tmpdir.rs`: a job whose
    `TMPDIR` is elsewhere passes, records and skips). A workflow's `triggers:` (`triggers.rs`, sent as `WorkflowDefinition.triggers_yaml`)
    becomes its `when:` in `main.yml`: `pushes` as `matches` on `<< pipeline.git.branch >>` combined in order with
    `and`/`or`/`not`, `pull_requests` as any branch (a base-branch list is a `circleci_ignores_pull_request_bases`
    warning), `manual` as a declared boolean parameter `run_<workflow>`, all `and` any `run_when`, and all of these
    `and` not scheduled; `schedules` match a scheduled pipeline by `scheduled_pipeline_signal`
    (`pipeline.schedule.name` by name; `pipeline.trigger.type` any schedule, so workflows naming different schedules
    are `invalid_triggers`; `none` makes `schedules` an error). `tags` (`tag_pipelines.rs`) match a non-empty
    `<< pipeline.git.tag >>` against the patterns, and their workflow's `pushes` and `pull_requests` also need an
    empty tag (only values are compared: GitHub OAuth projects read an empty value as true). Every entry of such a
    workflow (approvals, recorders, the gate) and the setup workflow's job get the legacy
    `filters: { tags: { only: /.*/ } }`, without which CircleCI runs no job for a tag; configs without `tags` are
    unchanged. A tag pipeline never skips and never records: both plan steps continue with every job ("A tag
    pipeline, so every job runs"), and the record steps (a job's, a recorder's, the store-mode gate's) stop first
    ("A tag pipeline records no pass."), each reading the tag from the plan's value in a quoted heredoc or from
    `$CIRCLE_TAG`. A branch's pass says nothing about a tag, and a tag's empty branch would save under `branch::`,
    which the next tag looks up first (`tests/circleci_tag_pipelines.rs`, `tests/circleci_tag_pass_store.rs`).
    mockci models tag pipelines (`circleci/tag_filter.rs`): a job runs for a tag only with a tag filter that takes
    it, and requiring a job without one is an error.
    `pushes` selects every pipeline on a matching branch that isn't scheduled, API and manual ones without
    `run_<workflow>` included (extra runs, never a skip). A workflow whose triggers take pushes or tags and leave out pull requests gets the
    `gate_without_pull_requests` warning, naming `cigen_gate_<workflow>` when there are several workflows, unless its
    `pushes` is `'**'`. An unknown `scheduled_pipeline_signal`, and under `pipeline.schedule.name` a schedule name with
    `<<`, `>>` or a quote (CircleCI pastes the name into the `when` raw), are `invalid_triggers` for a workflow with
    `schedules`. The setup job (`setup_job.rs`, on `cimg/base`; with a top-level `planner: { checkout: sparse }` its
    checkout is sparse and blobless, `sparse.rs`: a "Prepare a sparse checkout" step starts the repository with the
    config's folder, `.cigen/` and `.circleci/` in cone mode, then the shallow checkout command fetches with
    `--filter=blob:none` added; the shallow checkout writes the published host keys and `$CHECKOUT_KEY` as the
    repository's `core.sshCommand` key (below), so blobs come over the same remote with the checkout key, `tests/circleci_sparse_setup.rs`; not yet checked on real
    CircleCI: the SSH login with the checkout key, whether `cimg/base` ships its own `known_hosts`, blob fetches by ID
    over SSH, and whether the working directory starts empty) installs the cigen
    release that generated the config, runs `cigen plan --hash-dir`, looks up each job's pass marker with `restore_cache`
    (`passes.rs`; with `pass_store: { url }`, `cigen plan --store-url` looks them all up in one request with the
    pipeline's V3 OIDC token instead, every job hands its hash to `cigen_gate` through the workspace, and the gate
    records the jobs whose containers all passed with one hash: `store.rs`, no recorder jobs), and continues with the
    config from `cigen plan --circleci-continue` (which reads the job graph, its `after`, `restores`, placed forms and
    `when_placed` jobs, from the generated `.circleci/graph.yml` with `--graph`, `plan_graph.rs`, and fails, running
    every job, when the file's SHA-256 after the header isn't `--graph-sha256`'s, since an old graph could hold back a
    need a job now restores: as flags, written once
    per plan command, a project of about 150 jobs passed Linux's 128 KiB cap on one argument, and
    `tests/generated_command_sizes.rs` holds every generated command under 100 KiB; or every job, with the
    `skip_cache` pipeline parameter or in a
    scheduled pipeline, told apart by the one pipeline value `circleci: { scheduled_pipeline_signal: ... }` names:
    `pipeline.trigger.type`, the default, or `pipeline.schedule.name` for Server, read from a quoted heredoc since
    CircleCI pastes a schedule's name in raw; neither checked against real
    CircleCI yet; `none` reads neither, for GitLab, whose scheduled pipelines still skip), passing on only the
    parameter the setup job sets (`cigen_flags_unhonoured`, with commit flags; `build_continuation_steps`). `setup_options: { on_fail: { steps, scheduled_only } }` (#1073, unreleased, on main; `options::extract_on_fail`, `setup_job::on_fail_steps`) appends `run` steps, each `when: on_fail`, last in the setup job; `scheduled_only` puts the signal's test before each command and exits 0 on any other pipeline, and is refused with `scheduled_pipeline_signal: none`; only `run` steps, no `when`; `config/lower/checks.rs` refuses `on_fail` in a project without CircleCI (`tests/circleci_setup_on_fail.rs`). CircleCI
    passes the trigger's parameters on to the continued pipeline itself, and its continue API refuses one passed again
    when the trigger set it to a value other than its default ("Conflicting pipeline parameters."): passing them all
    failed every pipeline triggered with such a value, seen on real CircleCI. Commit flags (`flags:`,
    `src/schema/flags.rs`, CircleCI only; GitHub refuses them, `src/config/flags.rs`): with any flag defined
    (`CigenSchema.commit_flags`), the setup job runs `cigen flags` (`src/commands/flags.rs`, `src/commit_flags.rs`),
    which reads the checked-out commit's subject (the first line of `git log -1 --format=%B`; no shell, no `<< >>`
    value) and looks for each flag's literal `subject`; on a fork's pull request (`CIRCLE_PR_REPONAME` or
    `CIRCLE_PR_USERNAME` set) only `forks: true` flags count. A flag's `parameter` (`src/config/flag_parameters.rs`
    checks it) is a boolean pipeline parameter cigen declares (`CigenSchema.flag_parameters`, `flag_gates.rs`); the
    flags step passes `--parameter <flag>` for each one the pipeline was started with `true`, which sets the flag on
    any pipeline, a fork's or a scheduled one included (unreleased, on main). It writes `off` (the jobs whose `run_if_flag` names no set
    flag, by generated name), `none/off` (the same with only the parameters' flags set) and `rerun` (a set flag with `effect: rerun`, which
    reruns every job but the gated ones whose flags aren't set). With any gated job, generation also writes
    `.circleci/ungated.yml`, the continued config without the gated jobs (`plugins/provider-circleci/src/flag_gates.rs`).
    A job's `triggers:` (#827, `JobTriggers`, 0.6.0) works the same way: the flags step also passes the
    pipeline (`--branch`, `--tag`, `--schedule`, `--manual`, `flag_steps::pipeline_args`), and `cigen flags` adds every
    job its `triggers:` leave out to both `off` lists (`src/commit_flags/pipeline.rs`). Without `--branch` or `--tag`
    the pipeline is unknown and every limited job is off. Limited jobs count as gated (`JobDefinition.limited`), so
    `ungated.yml` leaves them out and a failed plan where one should run is lost. An approval job is the exception
    (#1072, unreleased, on main): `flag_gates::without_gated` holds every gated approval a job left in waits for,
    ungated, with its edges, and `plan_circleci/stale.rs` allows those approvals in `ungated.yml`. Before, the job behind
    a branch-only approval ran unheld when a branch's plan failed. `tests/circleci_ungated_approvals.rs`; GitHub has no
    such fallback, and `tests/github_held_jobs_planner_crash.rs` shows a held job still holds when the planner crashes. `src/config/job_triggers.rs` checks
    that they only narrow the workflow's `triggers:` and that a job's `needs` and `built_by` are within them. On GitHub
    Actions (#833, unreleased, on main) `src/config/github_job_condition.rs` turns them into an expression over the
    run's event, ref, base branch and schedule cron (`JobDefinition.left_out_unless`), which starts the job's `if:`
    (`orchestrator/convert.rs`). It refuses patterns an expression can't test and a schedule whose cron another
    schedule shares. A job behind a left-out job gets a guard that accepts the skip only when that expression is false
    (`plugins/provider-github/src/left_out.rs`, and the planner's clauses in `planner/jobs.rs`). The gate reads the
    job's `if:` as one that may be false, so it counts the skip as explained. mockci gives a scheduled run
    `github.event.schedule` (`Simulator::github_schedule`) and a merge group `github.event.merge_group.base_ref`.
    `changed_from_main:` (#836, unreleased, on main) leaves a job out unless its hash differs from its baseline at the
    branch's merge base with `main`. The setup job runs `cigen baseline` (`src/commands/baseline.rs`: the merge base,
    fetching `main` or the history when it must; fork, tag and unplanned hashes get keys nothing is saved under), saves
    each baseline on a push to `main` and then looks one up (`plugins/provider-circleci/src/baseline_steps.rs`, cache
    keys `cigen-baseline-v1-`), and `cigen flags --baselines` adds the matched jobs and the marked jobs that need them to
    both `off` lists (`src/commit_flags/baseline.rs`; on `main` every marked job). With an HTTP `pass_store` (#837),
    `cigen baseline --store-url` records and looks up baselines in the store with the setup job's V3 token instead
    (`src/store/baselines.rs`, keys `cigen-baseline/<scheme>/<generation>/<job>/<commit>/<hash>`, `BaselineKey`, which
    no pass key can be), and there are no cache steps; no token, a refusal or a broken answer finds none. The reference
    store records one only from a push to the default branch itself (`Caller::default_branch`, not a listed trusted
    ref; on CircleCI, checkout and config both from it and no SSH rerun), else 403, and reads baselines from the
    trusted scope only, never without a token (`crates/passstore/src/store.rs`; conformance cases in
    `crates/passstore-conformance/src/cases/baselines.rs`). A store-mode job always creates its gate `pass` folder, so
    `persist_to_workspace` finds it when the job has no token. `src/config/changed_from_main.rs` refuses it on GitHub,
    with `always_run`, on a job with no inputs and no marked need, and an unmarked job that needs a marked one.
    `cigen flags` also writes `gated` (every gated job), and both lists end with a `# end` line
    (`src/commit_flags/lists.rs`). `cigen plan --circleci-continue --flags-dir` refuses a directory whose `off` or
    `gated` it can't read whole (missing, not a file, not UTF-8, no end line) and an `off` naming a job `gated`
    doesn't, then leaves the `off` jobs out like passed ones, trimming the gate (`plan_with_off`,
    `plan_circleci/continuation.rs`); with any gated job, a plan that fails exits with an error and writes nothing, and
    without `--flags-dir` a `main.yml` with `ungated.yml` beside it is refused. It also refuses a `main.yml` older
    than `.cigen/` (`plan_circleci/stale.rs`): `gated` naming a job it doesn't run, or, with `ungated.yml` beside it,
    the jobs it runs and `ungated.yml` doesn't not being exactly `gated`. That refusal also writes a `stale` marker
    in the flags directory, and the plan step's `cannot_plan` then fails the setup job before continuing, on every
    commit: once the files are stale, `ungated.yml` can't be trusted either. Without `ungated.yml` (deleted by hand)
    only part of it is caught: a job removed from `.cigen/` or taken off its flag, or a matrix value removed, still runs
    from the old `main.yml`, though a job `.cigen/` gates never does. The plan step (`flag_steps.rs`) plans
    with no passes for `skip_cache`, a scheduled pipeline (with `none/`: subjects ignored) and `rerun`, and looks passes
    up otherwise. A gated job runs only when its flag was read and set: a failed `cigen flags` leaves an `unread`
    marker and empty lists, and the plan plans from `ungated.yml`; a failed plan copies `ungated.yml` (or, if it's
    missing, fails the setup job before continuing) and, when the flags it planned with switched gated jobs on (`off`
    differs from `none/off`; never on a schedule), leaves a `lost` marker. A schedule drops the `unread` marker, since it
    ignores flags. The setup job sets the boolean pipeline
    parameter `cigen_flags_unhonoured` on its continuation when either marker exists or a list is missing; a check step
    after the continuation fails the setup job, and the gate's first step fails `cigen_gate`, so the ungated jobs run
    but the pipeline isn't green. No flag can make a job skip: there is no such key. A job that needs a flag-gated job
    must wait for a subset of its flags (`after` may name one freely), checked instance by instance on the expanded
    config (`src/config/flag_needs.rs`). A matrix's `settings:` entries (`src/schema/job/matrix/settings.rs`) give the
    instances their `for` matches a `run_if_flag` and `circleci:` keys over the job's own, applied as each instance is
    made (`src/orchestrator/matrix_settings.rs`), before `${{ matrix.* }}` substitution, so the name and hash don't
    depend on whether the flag is set and a `circleci:` value can read the matrix (unreleased, on main). The
    `circleci:` keys are in the instance's hash. An entry that matches only combinations `exclude` removes is an error. Two flags with one `subject` and
    `run_if_flag: []` are `invalid_flag` errors (every problem in a flag's settings is, at its path), and a subject
    containing another's is a `flag_subject_overlap` warning. `run_if_flag` is in the job's hash, so adding it reruns
    the job once. A config without flags gets the old plan step, unchanged. A job with `inputs` and
    no `parallelism` hashes itself before its steps (written with no newline, like `plan --hash-dir`'s, so both have one
    checksum), and after them saves its marker, a copy of that hash, under it, unless it's a fork build; plan counts a
    marker only if it holds the current hash. A job with `parallelism` records through a recorder job
    (`recorder.rs`: `cigen_record_<job>`, `CIGEN_RECORDS: <job>` in its environment) that requires it, so it runs
    only when every container succeeded; in the setup job's image it checks out, installs cigen, runs the job's hash
    step and saves the marker (fork builds excepted). `cigen plan` leaves a recorder out with its job and never keeps
    a job for it, and the gate doesn't check recorders. Pass keys name the branch
    (`cigen-pass-v2-<job>-{{ checksum }}-branch:<branch>:`), and the setup job looks up its own branch's and then
    `main`'s. Hash steps name the job's config id (`JobDefinition.config_id`) and file the hash under the name it runs
    as (`cigen plan --job test:build/test`), so a job in a subdirectory or with `stage_prefix` skips. Each instance of a
    cigen `matrix:` job passes its entry (`JobDefinition.matrix_entry`) to its hash step's `--matrix` and to the setup
    job's `cigen plan --matrix <name>=<entry>`, so each has its own hash, key and pass. A job that uses pipeline values (`<< pipeline.* >>`) is hashed with them:
    `pipeline_values.rs` scans what the provider generates for each job (its settings, workflow entry, steps and their
    conditions, the checkout command and every command it reaches), and its hash step, recorder and the setup job's
    `cigen plan` read each value it and its needs use from a quoted heredoc ended by a line holding `<< pipeline.id >>`
    (`heredoc.rs`) and pass `--pipeline-value` and `--uses-pipeline-value`. A job using `pipeline.id` or
    `pipeline.number`, a tag the scanner can't read, or anything from an orb whose orb isn't in
    `circleci: { orbs_without_pipeline_values }` (any string or key in the job or a command it reaches that starts with
    `<orb>/`: a step, a step parameter holding steps, an executor; each listed orb pinned to an exact version, or
    generate fails) isn't planned; nor is one where a pipeline tag names a step (a bare step or a step's key, in any
    `steps:` list, its own or a command's), an executor (`executor:` or its `name:`), or sits anywhere in the parameters
    of a step that isn't built in (`BUILT_IN_STEPS`; a command may pass any parameter on as a step name) or in the
    `default` of a parameter typed `executor` or `steps`, orbs or not, since which step
    or executor runs is then picked per pipeline (`scan_tag_names`); and neither is a job that needs one, transitively. Uses are keyed by config id, so
    each instance of a cigen `matrix:` job hashes the values every instance uses: an instance reruns when only another
    instance's value changes (safe, never a skip). A value over about 128 KiB fails the steps that pass it ("argument
    list too long"): the setup job's plan then runs every job, and the job's own hash step fails it loudly, never a
    skip. Every workflow gets a gate (`gate.rs`: `cigen_gate`, or
    `cigen_gate_<workflow>` with several workflows) that requires every job with `terminal` and fails unless each left
    a marker in the workspace.
    `setup_options.compile_*` and `cigen_install: { job }` are errors on CircleCI.
    Strings YAML 1.1 would read as something else (`yes`, `1_000`, `1:20`) are single-quoted in both files
    (`cigen::yaml11::quote_for_yaml11`), and `tests/circleci_yaml11.rs` checks every generated CircleCI fixture.
    The shallow checkout (`shallow_checkout.yml`, with `checkout: { shallow: true }`) checks out `$CIRCLE_SHA1` or
    fails; it never falls back to the branch's tip, and a tag that moved since the pipeline started fails too. A branch
    build checks the commit out on a local branch of that name (`checkout --force -B`), as CircleCI's checkout does, so
    secret scanners and jobs that push back find the branch; a tag build stays detached. `circleci config validate`
    fails the generate only on CircleCI's `ERROR IN CONFIG FILE` verdict; a CLI that can't validate (the in-job agent
    helper, no network) warns `CIRCLECI_CLI_COULDNT_VALIDATE` (`context.rs`, `tests/circleci_cli_validation.rs`). A fork
    pull request fetches `refs/pull/<number>/head` (`tests/circleci_shallow_checkout.rs`). Before its first fetch it
    runs the provider's SSH preparation (`ssh.rs`, which a local clone's Prepare runs too): the published host keys
    of github.com, bitbucket.org and gitlab.com (`known_hosts`), pinned rather than scanned, `$CHECKOUT_KEY` at 0600
    when set, and `core.sshCommand` in batch mode with `StrictHostKeyChecking=yes` (an image's `no` or `accept-new` would take an
    unknown or changed key), so an unknown host or a missing key fails at once. Until 0.13.28
    it wrote neither, and on a Docker image ssh waited at its host-key prompt until the step timed out (#1051). A job's
    `checkout: { fetch-depth }` sets its own depth (`job::job_checkout`, #790): `0` is CircleCI's `checkout`, a
    positive number is the shallow command at that depth, and anything else is an error. The setup job and the
    recorders check out the project's way, since they only hash. The depth is in the job's settings, so it changes
    the job's hash.
    A job's `circleci:` block goes into the job (`job_keys.rs`): `environment` merges with `env:` (a clash is an
    error), `context` and `serial-group` go on the workflow entry, an executor key with an `image` or `services` is
    an error, and `steps`, `requires`, `name`, `matrix`, `filters`, `pre-steps`, `post-steps`, `override-with` and a
    `type` other than `approval` are errors with the fix. A pipeline value in any of them goes into the job's hash, and a `parallelism`
    that isn't a whole number from 1 is an error (`passes::parallelism`).
    A `context` entry may be `{ name, when, trust }` (#1119, `config::pipeline_contexts`): the loader leaves every
    name in the entry and moves the ones with `when:` to `Job::pipeline_contexts`, checked as a job's `triggers:`
    narrow. Such a job is gated: `ungated.yml` leaves it and its dependents out, and `cigen flags` lists them in
    `gated`. The setup job's "Choose contexts" step (`cigen plan --write-contexts`) writes one file
    (`commit_flags::contexts`), which its hashing and its plan (`--contexts`) read. The plan removes the contexts this
    pipeline doesn't attach from the entry and writes the attached, untrusted ones into the `environment` of every job
    whose hash takes them (`CIGEN_PIPELINE_CONTEXTS`, `plan_circleci::contexts`): those with an untrusted context with
    `when:` (`pipeline_contexts::hashes_choice`) and every job that needs one, followed through an approval but never
    an approval itself, which has no `jobs:` entry (`commit_flags::contexts::hash_readers`, #1131, unreleased, on
    main). A job whose contexts with `when:` are all trusted reads no list and stays gated (`plan_only`); an approval
    with a context with `when:` is refused. The job's hash step reads it
    (`--pipeline-contexts-env`) and fails without it, and the hasher mixes the list in (`hashing::pipeline_contexts`).
    A definition run by entries that disagree on reading it is refused; cigen shares a definition only for one name
    in two workflows with the same settings, and the plan refuses a `matrix` entry.
    A `<<` that is neither `\<<` nor a `<< pipeline.* >>`, `<< parameters.* >>`, `<< matrix.* >>` or `<<include()>>` tag
    is an error naming where it is (`tags.rs`): CircleCI would fail with "Unclosed '<<' tag".
    CircleCI's section tags in a command's steps (`<<# parameters.x >>…<</ parameters.x >>`, and the inverted
    `<<^ parameters.x >>`, #812) pass through as written. The step walk reads each step under each value the job's
    calls pass (`inputs::steps::parameters::instances`, which renders sections with `templates::sections::render`
    before filling; a value cigen can't see reads the text both ways), and so does the named-file reader
    (`inputs::steps::command_step_sections`), so a file only a section the job turns off names isn't in its hash. A
    command cigen inlines (one holding a module) renders its sections with the call's values. `cigen validate` refuses
    with `invalid_section_tag` (`config/command_sections.rs`, `tests/circleci_section_tags.rs`) a section that isn't
    closed, closes another, is nested, holds a `<<` that isn't a tag or an `<<include()>>`, is around a parameter the
    command doesn't declare as `type: boolean`, or sits in a job's own steps, and a call that doesn't pass a section's
    parameter when it has no default. A malformed `<<#`, `<<^` or `<</` is named as a section tag, never as a stray
    `<<`. Only CircleCI configs are checked: under GitHub's rules `<<#` is the shell's.
- **Output is deterministic**: all maps are ordered, and the golden tests check it.
- **Releases** (`.github/workflows/release.yml`, from `.cigen/workflows/release/`): a `v*` tag builds
  `cigen-<target>.tar.gz` for `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin`,
  `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` (`windows-latest`) and `aarch64-pc-windows-msvc` (`windows-11-arm`),
  each holding `cigen` and both providers (`.exe` on Windows, where protoc comes from its pinned win64 archive) with
  a `.sha256` beside it, installs each native build with `install.sh` (under Git Bash on Windows) and generates a
  fixture with it, then publishes a release whose notes are the version's
  section of `CHANGELOG.md` (which `sh scripts/changelog assemble` writes from the fragments in `changelog.d/`;
  the `lint` job's `scripts/changelog check` refuses an `## Unreleased` section and a malformed fragment), and pushes `docspringcom/cigen` images. A manual run builds and checks the archives
  only. `install.sh` (POSIX sh) installs the latest release or a given version into `~/.local/bin` after checking
  the SHA-256; on Windows (`uname -s` of `MINGW*`, `MSYS*` or `CYGWIN*`) it takes the architecture from `uname -s`
  (`-ARM64` at the end is Arm; Git Bash runs as x64 there) and installs the `.exe` files (32-bit `MINGW32*` is refused). The docs site serves
  `install.sh` at `https://cigen.dev/install.sh` (`docs/src/lib/install-script.mjs` copies it into the build), and
  `.gitattributes` keeps `*.sh` LF on Windows checkouts. Windows builds start with 0.2.1. v0.1.0 predates all of this; v0.2.0 is the first release with these assets.
- **Self-hosting**: `.github/workflows/` is generated from `.cigen/` (`cargo run -- generate`). Because cigen's own CI
  tests the commit under review, its config sets `cigen_install: { job: build_cigen }`: that job builds cigen and the
  provider binaries from source and uploads them as `cigen-bin`. Other repos use the release install step. The `ci`
  workflow has `skip: planner` (`.cigen/workflows/ci.yml`): `cigen_plan` waits for `build_cigen` and plans `lint`,
  `clippy` and `test`, and `cigen_gate` should be the branch's one required check. The `windows` job runs on every
  commit without waiting for `build_cigen`, whose Linux build it couldn't run. The docs workflow's `ci_gate` waits
  for the `cigen_gate` check, since `test` can now be skipped.

## Tests

- `cargo test --workspace` passes from a clean checkout. `tests/support` builds the provider binaries the integration
  tests spawn.
- `tests/golden_fixtures.rs`: every fixture in `integration_tests/` is generated into a temp dir and compared exactly
  with the output committed beside it (`<fixture>/.circleci/`, `<fixture>/.github/`). After an intended change, run
  `CIGEN_UPDATE_GOLDEN=1 cargo test --test golden_fixtures` and review the diff. It also checks that generation is
  deterministic and that split and inline configs generate the same files.
- `crates/filterpattern/tests/github_docs.rs`: GitHub's filter patterns (`*`, `**`, `?`, `+`, `[...]`, `!` and `\`), checked
  against every example in GitHub's filter pattern cheat sheet; what it leaves undefined (`*?`, `***`, `!!`, `[^a]`,
  `a-Z`) is an error. `**` crosses line breaks (`(?s:.*)`, the same in Rust and Java), and `**/` may match nothing only
  where a path part starts. mockci's branch filters, replay and `triggers:` (#36) use the crate.
- `tests/skip_scenarios.rs`: end-to-end skip tests. Each generates a GitHub workflow for a throwaway repository, runs
  it in mockci (`crates/mockci`, a GitHub Actions and CircleCI simulator with cache models, whose checkout on a
  `windows-*` runner has CRLF text from `core.autocrlf=true`; see [MOCK_CI.md](MOCK_CI.md)), changes
  the repository or the clock, and runs it again: an unchanged tree skips, a changed input or job definition runs (so
  does any key of a step), a failure records no pass, a pass expires after 7 idle days, a pull request reuses `main`'s passes but `main` can't
  reuse the pull request's.
- `tests/cigen_pipeline_values.rs`: `--pipeline-value` and `--uses-pipeline-value` on `cigen hash`, `plan` and `explain`:
  a value a job uses changes its hash and the same value gives the same one (an empty value differs from none; quotes,
  newlines, backslashes, `=` and `<nil>` are distinct values), a job that needs it changes with it, a job using none is
  unchanged, a missing value is an error, and `plan` writes `cigen hash`'s hashes and keeps a job with a missing value and
  the jobs that need it; a use naming no job in the config (an instance's name, a run name, a typo) and a value given
  twice are errors, and a job that needs a cigen `matrix:` job using a value changes with it.
- `tests/matrix_paired_needs.rs`: `needs: ['build-${{ matrix.arch }}']` gives each CircleCI and GitHub instance its
  pair alone; a need can name one instance; a pair that doesn't exist, and a matrix read in a job without one, are
  errors; in mockci, a change to the pair reruns the instance that needs it and the other instance skips, and a job that
  needs every instance reruns when one does.
- `tests/cigen_plan.rs`: `plan --hash-dir` matches `cigen hash --job` (and changes with an input), a job it can't hash
  gets a value nothing matches; `plan --circleci-continue` drops passed jobs and trims the gate, keeps a passed job a
  running job requires, and continues a config it can't plan unchanged; ids with `/` get subdirectories and none
  leave the hash directory. `tests/cigen_plan_circleci.rs`: merge keys, matrix entries, unresolvable `requires`,
  values YAML 1.1 would reread (quoted, kept as written; unquoted, config unchanged), one name in two workflows, a
  user job named like a gate, approvals with nothing after them, and passes checked against current hashes.
- `tests/mockci_reruns.rs` and `tests/mockci_checks.rs`: mockci's groundwork for the planner. `lookup-only` restores
  report a match without downloading; "re-run all jobs" and "re-run failed jobs" make the next attempt (failed jobs and
  their dependents run again, the rest keep their outputs and artifacts); the checks report shows what branch
  protection sees, and today's in-job flow reports a skipped job's check as a success, never "skipped".
- `tests/planner_scenarios.rs`: the generated planner in mockci. A job that passed gets no runner and the gate stays
  green; a change runs its jobs, every job that needs them and every job they need; a lookup that fails runs the job; a
  planner that crashes while hashing or deciding, or never runs, runs everything green; the gate fails on a failed job
  and is never skipped; "re-run all jobs" runs everything and "re-run failed jobs" records the job that passed the
  second time; a `schedule` run does every job and records it; `issue_comment` runs record nothing; a job's own `if:` still skips it and nothing records it; each cigen `matrix:` instance skips on its own pass; and no job
  ever prints `--expect`'s warning. `tests/planner_failures.rs`: unplanned jobs after planned ones (directly and
  through another) run when the planner crashes; a failure hidden by job-level `continue-on-error` is never recorded
  and runs again; a job with its own `failure()` keeps it and doesn't run its needs; a job whose `if:` uses
  `success()` runs when its inputs change though its needs were planned away; a cancelled job, or a cancel
  during the planner, fails the gate and runs again; a planned job that times out fails the gate and runs again; a needed job that times out skips its
  dependents, fails the gate and records only the jobs that passed; a time-out hidden by job-level `continue-on-error`
  passes the gate but is never recorded; a planner that times out runs everything green; the gate warns when the
  planner crashed, never ran or timed out, and not when it planned, and a failing job still fails it; two planned
  workflows name their gates. `tests/mockci_cancel.rs`
  replays the GitHub experiments mockci's cancel, ancestor-chain and `continue-on-error` models follow, and
  `tests/mockci_timeouts.rs` the one its `timeout-minutes` model follows. `tests/mockci_background_steps.rs`: mockci's background steps and step groups (`background:`, `wait:`,
  `wait-all:`, `cancel:`, `parallel:`), whose results reach the job only at a wait; `mockci_background_files.rs`: each
  works on the workspace and `HOME` as they were when it started, its changes merged back at its wait;
  `mockci_background_cancel.rs`: `cancel:` with a grace period, and a cancelled run.
  `tests/planner_hashes.rs` runs each golden fixture's generated
  planner and job hash scripts in a git copy of the fixture and checks every planned job's hash equals the planner's.
  `tests/plan_local.rs` runs each golden fixture's generated `cigen_plan` steps (and those of configs with a job that
  always runs, one that decides itself and a cigen `matrix:` job) and checks the local plan against them: the same
  planned jobs and hashes, the same `--always` jobs, and, with every lookup a hit, `skip` exactly for the jobs it says
  look up, with the key the generated lookup step restores. `tests/plan_local_warnings.rs`: a schedule-only workflow
  runs every job, a GitHub-matrix job shows no hash, edited or deleted tracked files and a directory outside git are
  warned about, and flags only a CI planner reads are refused locally. Unit tests in `src/planning/local/tests.rs`
  cover each verdict.
- `crates/passstore-conformance` (`cigen-store-conformance`): the protocol's cases as a black box, so another store
  (VisualCI's) is held to the reference store's behaviour. It reaches the store only over HTTP, with a command that mints
  tokens for claims (`CIGEN_CONFORMANCE_TOKEN_CMD`) and one that makes the store know a repository
  (`CIGEN_CONFORMANCE_SETUP_CMD`). Each case uses fresh repository ids, and every answer is checked against the
  protocol as it's read. Besides the scopes, refused requests and tokenless lookups, it checks that a pass answers only
  its exact key (not one that differs in hash, generation, scheme or the job's case), that a record's body picks no
  repository or scope, that pull requests' ref scopes stay in their repository, and that a token with a changed
  signature is refused. An answer slower than cigen's 2-second call timeout fails. Like cigen's client, it sends a
  token only over HTTPS or plain HTTP to this machine, and that plain HTTP skips any proxy. Failures it prints have
  every minted token replaced by `<token>`, and a failing command is named by its variable, never its text. The
  reference store passes it (`tests/reference.rs`) when it accepts tokens signed with a test key
  (`PassStore::accept_signed_tokens`, `/_admin/repository`). A store in any of the reference store's broken modes
  fails it. So do nine broken copies of the reference store made in review. Promotion on merge and quotas aren't covered: the first needs a GitHub App event, the second a full store.
  The reference store refuses a key that isn't DIRECTION's shape (32-bit numbers with no leading zero, a 64-character
  lowercase hex hash), as cigen's client does.
- `tests/pass_store_scenarios.rs` and `crates/passstore/tests/`: the reference pass store (`crates/passstore`,
  test-only) speaking DIRECTION's HTTP protocol, with OIDC tokens mockci hands to jobs with `id-token: write`. A pull
  request records into its own scope even when its body claims `main`, so `main` can't read its pass; pull requests read
  `main`'s; repositories are apart; a repository with no default branch set has no trusted scope; only `push`,
  `pull_request`, `merge_group`, `workflow_dispatch` and `schedule` may record (`issue_comment` and the rest can't);
  grants and tokens are unguessable and end with their job; a job without `id-token: write` gets no token; a fork's
  pull request gets no token and no secrets, so it records nothing, while a tokenless lookup reads a public
  repository's trusted passes only (never a pull request's, and nothing of a private repository); a fork's
  `pull_request_target` run that builds the fork's head gives the fork's code a token, yet its record is refused (403)
  and `main`'s next push runs (`tests/pass_store_pull_request_target.rs`); and the down,
  slow, garbage, wrong-key, error and quota modes each leave the job running and green. The scenario's steps play a
  client with curl. `tests/store_http.rs`: cigen's own client (`HttpStore`) against the same store: `main`'s pass is
  found by `main` and pull requests, a pull request's only by itself; untrusted events and tokenless runs never record;
  every failure mode makes a lookup an error within its timeout; a broken store's record is an error and a full one's
  `Recorded::No`; a lookup of 602 keys goes in batches and is a miss when the batches run past the deadline; a redirect
  to a server claiming a pass is a miss and never reaches it; another scope, a duplicate key and a missing or non-string
  `sha` or `ref` are misses; `recorded` must be a bool, and a body that isn't an object is an error; a tokenless record,
  an out-of-time lookup and a token over plain HTTP to another host, or to one named only in the URL's user info
  (`http://localhost@127.0.0.2`), send nothing; a tokenless lookup ignores a `ref` pass; `Debug` never prints the
  token. `tests/store_http_proxy.rs`: plain HTTP to this machine bypasses `HTTP_PROXY` and `ALL_PROXY`.
  `tests/cigen_store_plan.rs`: the same through the `cigen` binary with a job's environment: `main`'s recorded pass
  skips on `main` and pull requests, a pull request's never on `main`, untrusted events and tokenless runs record
  nothing, every failure mode plans the job to run within the deadline, and every failed record still exits 0.
- `tests/planner_cancel_scenarios.rs`: a cancelled `skip: planner` run, with the Actions cache and with `pass_store`:
  a cancelled planner runs no job and leaves no pass; a job cancelled while working, or at the step that marks it
  passed, has no pass and its dependent ends `cancelled`, never skipped; the gate fails on every cancel; "re-run all
  jobs" and the next run run what didn't finish and skip what did.
- `tests/pass_store_planner_scenarios.rs` and `tests/pass_store_gate_scenarios.rs`: the generated `pass_store`
  workflow in mockci against the reference store: `main`'s passes skip `main` and pull requests until an input changes,
  a pull request's never skip `main`, every store failure (down, slow, garbage, wrong key, 500, OIDC down) runs every
  job with the gate green, a full store records nothing, a failed job fails the gate and isn't recorded, a job without
  its `cigen_passed` or hash isn't recorded, nor one that fails after marking itself passed, a `workflow_run` skips
  on `main`'s pass but never records, and a fork reads a public repository's trusted passes tokenlessly, runs
  everything for a private one, and never asks for a token or records.
- `tests/github_pass_store.rs`: `pass_store:` changes no job's hash or definition; without it the planner uses the
  Actions cache and nothing names a store; with it the planner looks up with `--store-url`, `--generation` and every
  job's `--hash`, and no cache step, and the gate records with `cigen record` (`continue-on-error`) before the check
  that alone fails it, both with `id-token: write`; a plain-HTTP URL, a config with no planned workflow and an unknown
  key are errors.
- `tests/skip_untrusted_triggers.rs`: under `issue_comment`, `pull_request_target` and `workflow_run` a job runs and
  skips on a pass but never records one, so a later push to `main` still runs; `schedule` and `workflow_dispatch`
  record.
- `tests/circleci_trigger_schedules.rs`: `triggers: { schedules }` on CircleCI in mockci: with
  `pipeline.trigger.type`, a scheduled pipeline runs the workflows with schedules and the one without `triggers:`, not
  one whose triggers leave schedules out, and still runs a job that passed; with `pipeline.schedule.name` (Server),
  each schedule runs only the workflows naming it; `none`, and different names under `pipeline.trigger.type`, are
  errors in validate and generate.
- `tests/circleci_triggers.rs`: `triggers:` on CircleCI, rendered as the workflow's `when:` and run in mockci: a push
  runs the workflow only on branches its patterns select (`!` included), a manual run's parameter runs it on any
  branch, `pull_requests` runs it on every branch, a changed input runs its job, no `when` holds a quoted boolean
  (CircleCI counts `'false'` as true), `tags` are an error, and base branches a warning.
- `tests/circleci_job_triggers.rs`: a job's `triggers:` in mockci: a feature-branch push runs the preview job and main
  and the nightly schedule don't, with the gate green in each; a left-out job records no pass; a failing limited job
  fails only the pipelines that take it; `cigen flags` with no pipeline leaves every limited job out; a failed plan where
  one should run fails the setup job and the gate; the narrowing, `needs`, `built_by` and GitHub refusals.
- `tests/circleci_pipeline_contexts.rs`: contexts with `when:` (#1119) in mockci: the entry takes a context only in the
  pipelines its `when:` names, on pushes, tags, a named schedule and a manual run; a pass recorded with the context
  doesn't skip the job on a branch without it, and the jobs that need it run too; a trusted context shares passes; the
  job keeps one entry; a failed `cigen flags` leaves out the job and its dependents and fails the setup job, naming them
  and the pipeline's contexts; a config that sets `CIGEN_PIPELINE_CONTEXTS` is refused.
  `tests/pipeline_contexts_config.rs`: `when:` narrows like a job's `triggers:`, and `trust` must be a reason.
- `tests/circleci_changed_from_main.rs`: `changed_from_main:` in mockci: a branch that changes the gateway builds and
  deploys it on each commit; one that doesn't, `main` itself and a
  branch behind a `main` that changed it leave both out; no baseline runs them; a baseline at the same hash is never a
  pass; only `main` saves one; a fork or a tag looks up none; the refusals.
- `tests/circleci_store_baselines.rs`: the same in an HTTP pass store: `main` records a trusted baseline a branch that
  changes nothing reads, a branch behind `main` reads its merge base's, a baseline at the same hash is never a pass, a
  branch writes none even with its config edited to claim `main` (the store answers 403), and no token or a fork runs
  the jobs.
- `tests/workflow_triggers.rs`: `triggers:` rendered as GitHub's `on:`, run in mockci (with its tag push and
  `workflow_dispatch` events): pushes and tags start runs only where the patterns select them, `!` included; a
  scheduled run runs every job; a manual run skips unless `cigen_force` is set; a changed input runs its jobs under
  changed triggers; bad triggers are `invalid_triggers` errors; the gate warning.
- `tests/merge_queue.rs`: the same under a merge queue: the default `on:` runs on `merge_group`, a merge group skips on
  `main`'s passes, and with the in-job flow a job the pull request changed runs on the pull request, in the queue and
  on `main`.
- `tests/main_after_queue.rs`, `tests/main_after_queue_fails_open.rs` and `tests/main_after_queue_events.rs`: "main
  after the queue" with the planner, in
  mockci's fake of the Actions API. `main` skips and records the jobs its merge group passed with the same hash (after
  "Re-run failed jobs" too, from the second attempt's file), under the workflow's own `permissions`; another commit or
  hash runs; a user upload that takes the gate's artifact name fails the merge group's gate; other branches never look.
  Every doubt runs the jobs: an API error or 403, an answer that isn't JSON or a list of runs, an API that stalls past
  the deadline, more than one page, a run in progress, a missing or expired artifact, a file that isn't `<job> <hash>`
  lines. Another repository's run, or one whose head is a fork's, never counts. A job that reads the event or the ref
  (a step only on `push`, by `if:`, ref, `$GITHUB_EVENT_NAME` or `$GITHUB_WORKFLOW_REF`), or needs a job that does,
  runs on `main` and its push-only step with it, while the jobs beside it skip; an event read in the workflow's `env`
  runs every job. A module's own cache-save condition, including kache's write environment and the default-branch
  `format()` form, doesn't leave its job out (a `node` job skips on `main`); the same test in a user's step or the
  job's own `github:` does.
- `tests/circleci_run_when.rs`: a CircleCI workflow's `run_when` decides whether it runs in mockci, which evaluates a
  workflow's `when` with CircleCI's logic statements.
- `tests/circleci_skip_scenarios.rs`: end-to-end skip tests on CircleCI, through mockci's CircleCI mode: an unchanged
  tree skips and a changed input runs, a job that runs keeps the passed job it needs, a failure fails the gate and
  records no pass, the gate passes when every job was skipped, a fork build records nothing, and `skip_cache` runs
  every job.
- `tests/circleci_flags.rs`: in mockci, a commit without the flag leaves the gated job out and the gate passes; with it,
  a failing gated job fails the gate; a subject full of `$(…)`, backticks, `${{ }}`, `<< >>` and quotes evaluates
  nothing and still matches, and a flag in the body doesn't count; `effect: rerun` runs every job and records, so the
  next plain commit skips, and a changed input runs it again; a fork's pull request ignores flags without
  `forks: true`. `tests/circleci_flag_failures.rs`: when `cigen flags` fails (on a plain and a flagged commit) or the
  plan fails after a flag, or the `off` list goes missing, no gated job runs, the others do, and the setup job and
  the gate fail; a failed plan without a flag, or unread flags or a failed plan on a schedule, passes; without
  `ungated.yml` the lists still leave the gated job out, and a failed plan stops the pipeline; gated jobs (with and
  without `inputs`) renamed in `.cigen/` without regenerating don't run. `tests/circleci_flag_shapes.rs`: a gated matrix job, parallel job, pair joined by `needs`, a workflow whose
  only job is gated and a `forks: true` flag on a fork's pull request, and adding `run_if_flag` reruns a job once.
  mockci doesn't model CircleCI tag or API pipelines, so those are untested. `tests/flags_config.rs`: the
  `invalid_flag` errors and the overlap warning. `src/commit_flags/tests.rs` and
  `src/commands/plan_circleci/flags_tests.rs`: matching is literal and case-sensitive, the subject is the head
  commit's first line, revert and merge subjects match as substrings, `off` may name only gated jobs, and a plan that
  can't leave an off job out fails rather than run the gated jobs.
- `tests/circleci_scheduled_pipelines.rs`: a scheduled pipeline runs a job that passed and records its pass, and pushes
  skip on it after, with the default signal (GitHub App and OAuth projects) and with `pipeline.schedule.name` on
  Server, also when the schedule's name holds quotes, `$(...)`, a backslash and `$HOME` (it runs every job and runs
  nothing); a signal the pipeline doesn't define fails to compile (neither compiles on GitLab), `none` compiles on a
  GitLab project and its schedules skip like a push, and an unknown signal is a generate error.
  `tests/mockci_circleci_triggers.rs`: mockci's trigger values per event and integration, and its refusal of values
  the pipeline doesn't define.
- `tests/circleci_continuation_parameters.rs`: pipeline parameters a pipeline is triggered with reach the continued
  pipeline unchanged, and the continue request doesn't pass them again (mockci refuses that, as CircleCI does): strings
  holding a double quote, a newline, a backslash or JSON, an empty string, a boolean, an integer and an enum; a value
  holding a line that could end its heredoc arrives intact and runs nothing; a parameter name that can't be quoted
  safely is a generate error.
- `tests/circleci_skip_branches.rs`: a pass on a feature branch is never reused on `main` (a job that fails only on
  `main` runs and fails there), and a branch reuses its own passes and `main`'s. `tests/circleci_skip_pipeline_values.rs`:
  a job that uses a pipeline parameter (in a step, through a command, in its environment, in a `when` condition) skips
  on a pass with the same value and reruns with another, for strings with quotes and newlines, empty strings and
  integers; a job that needs one reruns when only that value changes; one using `pipeline.git.branch` runs on a feature
  branch; a value holding a line that could end its heredoc hashes intact and runs nothing. `tests/circleci_pipeline_value_scan.rs`: images and services pass their values; `pipeline.number`, an orb step and a job that needs one get no hash step; a pinned orb in `orbs_without_pipeline_values` is planned, moving its pin changes the hash, and an unpinned one is a generate error. An orb step as a mapping key with parameters isn't planned, and neither is a job where a pipeline value picks the executor, an executor's `name`, a bare step, a step in a `when`, a config command's step, a step parameter holding steps or a command's string
  parameter, or the default of an `executor` or `steps` parameter; `run: echo << pipeline.… >>` and a string
  parameter's default are still hashed.
  `tests/circleci_skip_job_ids.rs`: a job in a subdirectory, and one with `stage_prefix`, skip and run.
- `tests/circleci_skip_matrix.rs`: each instance of a cigen `matrix:` job saves exactly the key the setup job looks up
  (branch-scoped v2), instances with the same inputs still get different keys, an unchanged tree skips every instance,
  one instance's changed input or matrix value reruns only that instance, a job that needs the matrix job reruns when
  one instance does and keeps them all, a parallel instance records through its recorder, and typed matrix values
  (booleans, integers) hash the same in the setup job and the instance, as do values holding a pipeline tag or a
  bare `<<`, which reach `--matrix` escaped as `\<<`. `tests/cigen_plan_matrix.rs`:
  `cigen plan --matrix` hashes each instance as `cigen hash --matrix` does, and one naming no `--job` is an error.
- `tests/circleci_skip_parallelism.rs`: a job with `parallelism` whose containers all pass records one pass, saved by
  its recorder under exactly the key the setup job looks up (also for a job that needs a cigen `matrix:` job), and next
  time the job and its recorder are left out; a changed input runs both again; one failed container records nothing;
  a recorder that fails leaves no pass and doesn't fail the gate; a job that uses a pipeline value records with it,
  under the key the setup job looks up, and skips; a fork build records nothing. `tests/cigen_plan_circleci.rs`: a recorder leaves with its job and never
  keeps it, and a job only named like one is the user's.
- `tests/circleci_job_keys.rs`: a job's `circleci:` block reaches the job (and its `environment` reaches a step in
  mockci), `context` and `serial-group` reach the workflow entry, a pipeline value in either goes into the hash, a job with
  no `image` sets its own `machine`, and each clashing key is an error naming the job, as is a `parallelism` that isn't
  a whole number from 1 (a parameter, a pipeline value, a quoted string).
- `tests/mockci_circleci.rs` and `tests/mockci_circleci_setup.rs`: mockci's CircleCI mode with hand-written configs:
  `BASH_ENV`, commands, `when`, `requires` with statuses, filtered requirements ignored (unless all are), workspaces,
  `circleci step halt`, a `/tmp` per job, the project-wide cache (prefix keys newest first, immutable, gone after 15
  days), workspaces (layers from upstream jobs, none from a job that failed first), setup workflows that continue once
  with checked parameters, and `finish`. `tests/mockci_circleci_strict.rs`:
  what it refuses, including paths that would reach the host and `.Environment` names CircleCI wouldn't render.
- `tests/circleci_http_pass_store.rs`: `pass_store: { url }` on CircleCI against the reference store: `main` records its
  jobs' passes in the gate and its next pipeline skips them, until a changed input runs them again; a branch skips on
  `main`'s passes and records into its own scope, which `main` never reads; the store down, slow, garbled, answering the
  wrong key or a 500, a project it doesn't serve (403) and no token each run every job with the gate green; a fork build
  runs everything and records nothing; a `parallelism` job with a failed container, or whose containers hashed
  differently, records nothing; a job whose own token doesn't say `ssh-rerun: false` (true, missing, the string
  `"false"`) records nothing while the gate's token does; and a hash file holding more than one hash (a job trying to
  pass a `--job` for another) records nothing.
- `tests/mockci_circleci_oidc.rs` and `crates/passstore/tests/circleci.rs`: mockci's `circleci run oidc get --v3`
  against the reference store (DIRECTION's "Pass stores on CircleCI"). `main`'s job records a trusted pass that a branch reads; a branch's record,
  whatever its body says, goes to its own scope, so `main` at the same commit has no pass; only a checkout and a config
  both from the default branch are trusted (not `main` checked out under a branch's config); a token whose checkout or
  config comes from another repository (a fork build, even from the fork's `main`), another organization, or a project
  the store doesn't serve is refused, and a job rerun with SSH (a token whose `ssh-rerun` is missing or anything but
  `false`) may read but not record; nothing is trusted until the
  project's default branch is set; projects, and a project and a GitHub repository, never share passes; a job's
  `environment:` can't change its claims; a job's token ends with it; a fork build gets no token and no project
  variables; and the command refuses claims other than `aud`, versions other than V3 and `--aud` with `--claims`, and
  defaults the audience to the organization's id.
- `tests/mockci_circleci_parallelism.rs`: a job with `parallelism` runs every step in each container, with its own
  `CIRCLE_NODE_INDEX` and `/tmp`; one failed container fails the job and blocks what requires it; a `save_cache` that
  fails partway stores nothing.
- `tests/mockci_symlinks.rs`: in both modes, a cached directory symlink restores as a symlink, and a restore never
  writes through a symlink to outside the job; an artifact stores what its symlinks point to and leaves broken ones
  out, as upload-artifact does.
- `tests/mockci_circleci_workspace_links.rs`: a persisted symlink attaches as a symlink; attaching replaces a
  symlink in its way and refuses a destination that leaves the job.
- `tests/mockci_circleci_workspace_paths.rs`: persisted paths that would reach the host (`.//<absolute path>`, through
  a symlink) are refused before anything changes there, and attaching fails when concurrent jobs persisted the same
  file but not when one is upstream of the other.
- `tests/config_layouts.rs`: both layouts load and hash the same, and the errors for both layouts present, a key in
  two files, unknown and provider-only keys, duplicate job ids and input group cycles.
- `tests/env_values.rs`: numbers and booleans are job and step `env` values and reach the generated workflow as text;
  a value that isn't a scalar is an error naming its key.
- `tests/json_schema.rs`: the committed schemas match the types, every config in the repository follows them, and they
  reject keys the loader rejects.
- `tests/github_provider.rs`: what the GitHub provider renders from commands, services and the top-level `github:`
  block, and its errors for steps it can't render.
- `tests/validate.rs`: `cigen validate` reports several problems at once with their fields in JSON, names the line
  of a YAML syntax error, and prints the same text as `generate` and `hash --job`. `tests/validate_unknown_keys.rs`:
  every unknown key at the top level, in workflow settings and in a job is reported in one run, in document order.
  `tests/validate_modules.rs`: a module that fails for one provider, clashing module services (across jobs, or with a
  top-level service) and a module listed before the one it needs fail `validate` with the same text as `generate`.
- `tests/glob_inputs.rs`: what a glob matches, inside git and outside it (the two must agree): `**/*.md` includes root
  files, `docs/**/*.md` includes `docs/a.md`, `*.md` matches at any depth, `/*.md` only at the root, `docs/*.md` only
  directly in `docs/`, a directory matches everything under it, and `hash --pattern` matches the same way. Each case
  changes a file and checks whether the hash changes. The same tree hashes the same in git and outside it; the
  `windows` job in cigen's own CI runs these tests and the library's on `windows-latest`.
- `tests/submodule_inputs.rs`: a submodule under an input glob hashes by its pinned commit (a new pin changes the
  hash, an edit inside it doesn't), the same checked out, deinitialised or with its directory gone; a glob reaching
  inside it (`e2e/assets/**/*.c`, `e2e/assets/src/a.c`, `**/*.c`, `..` and `//` spellings), a link to a directory
  holding it, and a link to a directory or file inside it change with its pin, and a link into it hashes the same
  checked out or not, a chain of two links included; `**/package.json`, which cigen adds, doesn't count it, while a
  node module's lockfile inside it does, and fails to hash when it isn't checked out; a file a step names inside it,
  and a local action that is one, count its pin, checked out or not; a link through it and out with `..` hashes its
  target and its pin; `explain` lists it by its pin. The link, step and module cases are in
  `tests/submodule_links_and_steps.rs`; `tests/submodule_outside_git.rs` checks that, outside git, a glob, a step word,
  a link and a local action reaching it each fail to hash; shared helpers are in `tests/support/submodule.rs`.
- `tests/cigen_state_untracked.rs`: in mockci, a job with a skip flow and a step that fails on any untracked or
  ignored file (`git status --porcelain --ignored`) or a `.cigen/cache`, `.cigen/skip-cache` or `.cigen/bin`
  directory passes, with the cigen an install job hands on, in a job without inputs too, on a run after a skipped one,
  and under `skip: planner`.
- `tests/cigen_state_home.rs`: with one home shared by every job and run (mockci's `shared_home`, a self-hosted
  runner's), a marker named for the very hash a changed commit has doesn't skip it, and a home cigen can't write keeps
  the job green and records nothing, in both modes; every lookup, restore and save names
  `~/.cache/cigen/skip-cache/<job>`.
- `tests/symlink_inputs.rs`: inside git and outside it, re-pointing a link changes the hash, changing the file a link
  points at changes it even outside the job's inputs, and so does adding a file under a linked directory; a dangling
  link and one that leaves the project hash by their text; links to their own directory, to the root and to each other
  terminate; a project below the repository root follows a link into a sibling directory; re-pointing a chain's middle
  link at an identical file changes the hash; and twelve packages linking each other (and to the root) hash in well
  under ten seconds.
- `tests/github_matrix_planned.rs`: a planned GitHub matrix skips whole on its unit pass, runs when a dependent runs
  (its entries skipping their steps), reruns every entry when an input or the matrix changes, records no unit pass
  after a failed entry with fail-fast on or off, and is left out from an expression, with `continue-on-error` or with a
  runner from the matrix. `tests/hash_unit_output.rs`: `--unit-output` writes the hash `cigen hash` prints without an
  entry, which every part of the `strategy` moves, and `--expect-unit` compares it.
- `tests/matrix_skip.rs`: a job with GitHub's own matrix runs its generated hash step once per entry: two entries get
  different skip keys, and after one entry passes and another fails, the failed one runs again with unchanged inputs.
- `tests/github_matrix_entries_skip.rs`: the same in mockci, end to end. An entry that fails (`b`) and one fail-fast
  cancels (`c`) run again on the same commit while the entry that passed (`a`) skips; a commit that changes nothing
  the job reads skips every entry; a change to the job's input reruns every entry, since they share it. Mutation
  check: with the entry left out of the hash, `b` skips on `a`'s pass in the first run.
- `tests/mockci_matrix.rs`: mockci's matrix (MOCK_CI.md), each case after a probe run: axes, `include` and
  `exclude`, `runs-on: ${{ matrix.os }}`, a matrix from a job's output, a job whose `if` is false skipping without
  reading its matrix, one that can't be read or is empty failing without entries, `fail-fast` on and off, and
  "re-run failed jobs" refused over a matrix.
- `tests/mockci_matrix_contexts.rs`:
  - the `strategy` context each entry sees, and the one a job without a matrix sees;
  - `matrix` or `strategy` in a job's `if` refused;
  - an expression in a job's `continue-on-error` refused;
  - an entry failing under `continue-on-error` leaving the job successful.
- `tests/git_ownership.rs`: `cigen hash` in a checkout git treats as owned by another user
  (`GIT_TEST_ASSUME_DIFFERENT_OWNER`), at the repository root and in a subdirectory, matches the hash computed as its
  owner.
- `tests/explain.rs`: `cigen explain` lists declared and derived inputs (module inputs included) with their files and
  the jobs a job needs, in JSON and text, and its hash equals `cigen hash --job`'s before and after an input, a module
  input or a needed job changes, and for a matrix entry.
- `tests/unclaimed.rs`: `cigen unclaimed` counts declared, derived (step-named, lockfile, toolchain pin) and per-matrix
  instance inputs as claimed, the config's files and `unclaimed` globs apart, untracked files not at all; `--check`
  exits 1 only while a file is unclaimed; a stale glob is named; `unclaimed` leaves a job's hash as it was; invalid
  entries are config errors.
- `tests/expand.rs`: expanding every config in the repository gives a `cigen.yml` that loads to the same config and
  expands to itself; the JSON form is the same document; an invalid config isn't expanded.
- `tests/cli.rs` runs the trycmd snapshots in `tests/cmd/*.trycmd`: every command's help, `validate` on a broken
  config (text, JSON and `generate`'s matching errors), and `validate`, `explain`, `hash --job` and `expand` on a
  small project. Refresh them with `TRYCMD=overwrite cargo test --test cli -- cli_coverage` and review the diff.
- `tests/analyze_rules.rs`: every rule's `fires/` fixtures report exactly their `expected.txt` findings (line, and
  edits or prompt), each finding's `--fix` applies, its `verify` then reports nothing and the YAML stays valid,
  `quiet/` fixtures report nothing, a rule with its condition negated misses its `fires/` cases, and rules saying cigen
  `generates` the fix are quiet on every fixture's golden workflows. `tests/analyze_command.rs`: the JSON report
  against `tests/golden/analyze_report.json` (prose redacted), the baseline with `--fail-on-new`, and `--fix-safe`
  leaving low-confidence findings alone. `tests/analyze_cli.rs`: hostile file names and job ids, symlinked and
  non-UTF-8 workflows, an empty repository, ids that survive an inserted step, `--path`, `--finding`, `--prune` with
  `--rule`, the text report hiding accepted findings, and `--fix` applying what it can. Unit tests in
  `src/analyze/**/*tests.rs` cover positions, edits (comments kept, block scalars, anchors and CRLF declined, a step
  never merged into the one before, local edits matching whole-file ones), rule loading, and reading and writing
  without following links (`safe_file`). `tests/analyze_hostile.rs` covers repositories that try to reach an agent or
  the machine through cigen.
- `tests/replay.rs`: `cigen replay` over histories built in the test, with exact counts: an unchanged input skips, a
  change outside the inputs skips, a lockfile change (a derived input) runs, a revert skips, a job definition change
  runs, a marker expires after 7 idle days and a hit refreshes it, a range replays first-parent commits only,
  `--config` applies to a history with no config, `--workflow` filters, and durations give minutes saved.
- `tests/replay_needs.rs`: a job reruns when a job it `needs` changed.
- `tests/replay_after.rs`: under `skip: planner` a passed job runs with a job that needs it (`ran_for`), one in that
  job's `after` skips (`skipped_while`, named in the text), and without the planner neither changes.
- `tests/act_node_runtime.rs`: the Node step for `act` only with `act: { node: true }`, its script without anything a
  project needs for itself (no `protoc`), and `act:` taking only `node`.
- `tests/after_scenarios.rs` (GitHub planner, mockci) and `tests/after_circleci.rs`: a frontend build that needs e2e
  and is after two unit-test shards. A change that runs the build leaves the passed shards skipped, a change to a shard
  reruns the build (which reads the new value), and a failing shard fails the gate and holds the build back. The
  GitHub test pins the condition's truth table: the dependent runs only when each `after` job succeeded or was planned
  to skip, not when one failed, was cancelled, or was skipped because something it needs failed.
- `src/orchestrator/after_checks/tests.rs`: each refusal and the edges it lets through (another job's `needs` read,
  shell text, `github.event.needs`, another artifact name or cache key), per matrix instance; every check was
  mutation-tested (removing it fails its test). `tests/after_refusals.rs`: `generate`, `plan` and `validate` refuse,
  on GitHub and CircleCI. `decide_after_tests.rs`, `tests/plan_local.rs` and `tests/explain.rs` cover the closure,
  the local plan's agreement with the generated decide step, and explain's listing.
- `tests/replay_model.rs`: replay counts no skip that generated CI couldn't make: a config with no GitHub provider is
  refused (or its commits left out), several providers model only GitHub, the `cigen_install` job always
  runs, each cigen `matrix:` instance skips on its own, a workflow behind a path filter or cigen's default trigger on another branch is left
  out unless named, a job it can't hash at one commit counts as ran there, a job with inputs at some commits isn't
  marked as always running, each cigen matrix instance counts as a job, a GitHub matrix counts its entries (Windows
  entries skip too; one from an expression counts as one and says so), without a Windows release (before 0.2.1) Windows
  runs always run, with an install job a run on another OS or architecture, or any but a Linux run when the install
  job's platform can't be told, always runs, a container job counts every entry of its matrix (and a matrix with no
  entries none), and a nested matrix runner resolves per entry while a compound one never skips.
- `tests/replay_needs_and_if.rs`: a job whose need always runs always runs, a job with an `if:` that's false on a push
  or can't be told and the jobs that need it are left out, one whose `if:` holds on every push counts, and under the
  planner a job that a running job needs, or that one the planner leaves out needs, runs, while under `skip: in_job` it
  still skips.
- `tests/artifact_from_skipping_job.rs`: `cigen generate` warns once when a job downloads artifacts from a job it
  needs, directly or two levels up, that skips its own steps (`skip: in_job`), and not under `skip: planner` unless the
  planner leaves that job out (a GitHub `strategy.matrix`, a Windows runner, `if: always()`); the action's name in any
  case.
- `tests/planner_artifact_consumer.rs` (issue #240): a `!cancelled()` downloader is planned with its own `if` and the
  plan check (one without a download keeps today's rule); in mockci, with the Actions cache and the pass store, only
  its input changing runs it and the jobs it downloads from, whose artifacts it finds, and an unchanged push skips all
  three; a failed producer leaves it running, green, and recording nothing, so the next push runs both; a cancelled
  run leaves it to its `if` (`!cancelled()` skips, `always()` runs) and records nothing; a `failure()` downloader from
  a planned job warns, and one without `inputs` warns and makes its needs run on every commit.
- `tests/planner_downloader_through_left_out.rs`: a planned downloader that needs a left-out `always()` job that
  uploads nothing, which needs the planned producer: it records and the same commit skips all three (under #278 it
  never recorded, and the next push failed its download), and a change to the downloader alone runs the producer too
  (`decide::running` closes the plan through the left-out job), so the download finds its artifact.
- `tests/planned_matrix_producer.rs` (#608): a planned build job that runs GitHub's own matrix and uploads an artifact,
  and a planned job that downloads it: a commit that changes only the downloader's inputs runs both, and every entry of
  the build runs its steps rather than skipping on its pass (`job::flow::no_downloader_runs` sets the entries' lookup
  `if` to each downloader's plan being `skip`), so the download finds its artifact; a commit neither reads skips both. A
  download in a command with `continue-on-error` counts too (#617 review: otherwise it passed on nothing and recorded);
  a commit that runs only a dependent that downloads nothing leaves the entries skipping on their pass; a matrix with no
  upload step gets no condition.
- `tests/planner_in_job_producer.rs` (issue #273): a planned downloader whose producer checks its own pass in the job
  (`skip: in_job`) never records, with the Actions cache and the pass store: when only its input changes, the producer
  skips its steps and uploads nothing, the downloader's `continue-on-error` download lets it pass on nothing, and the
  same commit runs it again (`Planning::needs_passed` requires `build`'s `cigen_ran`). When `build` ran, `report`
  records and skips with it, with a plain download too, also on an unrelated commit, and a change to `build`'s input
  runs both; behind a GitHub-matrix producer the gate writes no record step. A planned job without a download records
  as before. Unit tests in `planner/graph.rs`: a left-out need without a skip flow (the
  `cigen_install` job), or one that uploads nothing, doesn't stop the record, and a `failure()` need doesn't either
  (`tests/planner_artifact_consumer_edges.rs`), since it skips on every green run.
- `tests/in_job_downloader.rs` (issue #279): a downloader and its producer both checking their own pass in the job
  (the default skip, or `skip: in_job` in a planner workflow): when only the downloader's input changes, the producer
  skips its steps and uploads nothing, the downloader's `continue-on-error` download lets it pass on nothing, and the
  same commit runs it again. When the producer ran, the downloader records (`needs.build.outputs.cigen_ran`), skips
  with it, with a plain download too and on an unrelated commit, and reruns when the producer's input changes. A job
  without a download still records; a planned producer, a `failure()` producer, the `cigen_install` job (no skip
  flow) and a producer that uploads nothing don't count, and an upload in a command or a third-party action does; a
  producer behind another job, or a GitHub matrix, means it never records. A plain download behind either records
  all the same, and skips with its producer (its download fails if the producer uploaded nothing). A download with an
  empty name (`''`, null, blank) downloads every artifact and passes on none (mockci does too), so it's guarded like
  `continue-on-error`: when only the downloader's input changes, the same commit runs it again.
- `tests/strict_download_records.rs` (#284 recheck): a plain download (a named artifact, no `if` or
  `continue-on-error`) behind a producer that checks its own pass in the job and that the downloader can't read (one
  reached through another job, by default and under the planner; a GitHub matrix, from the generated workflow) records
  and skips with it on the same commit and an unrelated one. A job the planner always runs that needs a `failure()`
  job doesn't make the jobs behind it run. Unit tests: `src/planning/downloads.rs` (which downloads may pass on
  nothing), `planning::local` (`a_failure_job_runs_nothing_it_needs`).
- `tests/replay_downloader_records.rs` (#285): replay records a downloader as the provider does: one whose
  `continue-on-error` download follows a producer that found its pass records nothing and runs again on the next
  commits (by default and under the planner), a plain download records as before, and behind a GitHub-matrix producer
  a lenient downloader never records.
- `tests/status_job_in_job_record.rs`: a job whose own `if` decides for itself and checks its own pass in the job
  (`skip: in_job`, or a `failure()` job under the planner) records only when every job it needs succeeded
  (`SkipFlow::record_only_when_needs_succeeded`: `!contains(needs.*.result, …)` for `failure`, `cancelled` and
  `skipped` on its record and save steps), so a run with a failed need does its work again next time; with every need
  green it records and skips as before.
- `tests/replay_left_out_stages.rs`: a job in a stage that needs the stage of a job left out for its `if:` is left
  out too.
- `tests/replay_planner_closure.rs`: under `skip: planner`, replay runs a job when a job that needs it runs, for a job
  in a subdirectory and one in a stage, and on every push when a job it leaves out for its `if:` needs it (one false on
  a push, one it can't tell, either way round, and a matrix instance whose `if:` is false once filled in).
- `tests/replay_git.rs`: with `GIT_DIR` set, replay still hashes each old commit's own file list; the repository's
  hooks don't run; a worktree left by a killed replay is removed; SIGTERM stops a replay, which removes its worktree, reports the commits it finished (all in
  `--records`) and exits 130. `tests/replay_progress.rs`: progress every 10 commits on stderr, and records equal to the
  report's commits.
- `tests/config_outside_project.rs`: a config outside the project (`--config ../cigen.yml`) checks its modules against
  the project, in `cigen replay` and `cigen hash`; a commit its modules don't fit counts every job as ran.
- `tests/generated_skip_flow.rs`: the generated workflow gives a skip flow to a job with inputs and to each cigen
  `matrix:` instance (whose hash step passes its entry), but not to the `cigen_install` job, and an instance named like
  the install job (under a default stage prefix) doesn't count as it. A job that needs a matrix job keeps its skip
  flow on GitHub and CircleCI (the expanded config names the instances, since the job graph resolves `needs`).
- `tests/needs_always_run_circleci.rs`: on CircleCI a job whose need has no inputs gets no pass flow, and an approval
  job passes its needs through (a no-inputs job before it still stops the skip).
- `tests/circleci_windows_executor.rs` (#300): a CircleCI job on a `windows.medium` resource class runs on every
  pipeline, and so does the job that needs it, also after a commit that only changes `.gitattributes` `eol`, while a job
  beside them skips; `cigen generate` warns about it. Unit tests (`src/skip_flow/circleci_windows_tests.rs`): each way of
  naming a Windows executor, a pipeline parameter in an executor, resource class or image (counted as Windows),
  executors that aren't (another orb's, an alias of another orb, a self-hosted runner's `namespace/name` class), and
  the jobs behind one.
- `tests/no_inputs_need_warning.rs`: `cigen generate` warns once for a no-inputs job that jobs with inputs need,
  counting each matrix instance and jobs that need it through others, but not an approval job or a reusable workflow
  caller, with the code `no_inputs_need` in JSON.
- `tests/job_without_inputs_warning.rs`: `cigen validate` warns (`job_without_inputs`) about a job without `inputs`
  beside jobs with them in the same workflow, naming one other job or counting several; not with `skip: false` (on
  the job or a template), which generates the same files on both providers and is refused on a job with `inputs`; not
  when no job in the workflow has `inputs`, another workflow's do, or the other jobs set `always_run`; and not for the
  `cigen_install` job, an approval job or an `after_all: finished` job.
- `tests/always_run.rs`, `tests/always_run_circleci.rs`: in mockci, an `always_run` job runs on a second push of
  the same commit, in the job, under the planner (with the cache and with a pass store) and on CircleCI, while the job
  that needs it skips; under the planner the job it needs runs with it and a job in its `after` skips; a failed need
  stops it; turning it off keeps the dependent's pass (it isn't hashed); validate refuses it on a step and on a job
  without `inputs`.
- `tests/needs_always_run.rs`: in mockci, a job whose need has no inputs, directly or two levels up, runs on a commit
  that changes none of its inputs, under `skip: in_job` and under the planner.
- `tests/stage_needs_hashed.rs`: a job in a stage that needs another stage gets a new `cigen hash` when a job in that
  stage changes, and `cigen replay` reruns it on that commit.
- `tests/matrix_instances.rs`: in mockci, each instance of a `matrix:` job with `rust: { toolchain: '${{ matrix.rust
}}' }` installs its own toolchain and skips on its own; changing one entry's toolchain reruns only that entry; a
  step, an input or a module file reruns every entry; `cigen hash --matrix` takes only an entry the matrix lists.
  `tests/matrix_needs.rs`: a change that reruns one upstream instance reruns the plain job and the matrix job that
  need it, and a job that needs a matrix job with `${{ matrix.<key> }}` module parameters hashes.
  `tests/validate_matrix.rs`: each entry's value is validated like a literal one, an unknown key and a cigen matrix
  with a GitHub `strategy` are errors.
- `tests/skip_job_ids.rs`: a job in a subdirectory, and one with `stage_prefix`, skip and run in mockci: their hash
  step names the config id (`build/test`), not the generated name. `tests/install_cigen.rs` covers an install job in a
  subdirectory, which builds cigen and gets no skip flow.
- `tests/local_actions.rs`: `uses: $/path` and `./path` actions and what they use in turn are inputs, a `uses:` cigen can't place gives a hash used once, remote actions keep a stable hash, and editing a `$/` action makes the job run in mockci.
- `tests/local_action_escapes.rs`: links in an action's directory are hashed by what they reach (a file, a directory),
  and one out of the repository or a dangling one (which says so) makes the job unhashable; in mockci, editing the
  shared script an action's `run.sh` links to makes the job run; a JavaScript or Docker action's `main`, `post` or
  Dockerfile outside its directory is unhashable; a Dockerfile-only action is hashed; `./` resolves from the repository
  root for a project in a subdirectory; `uses` inside `env:` or `with:` is data.
- `tests/local_action_path.rs`: a literal file under the action path is hashed and an edit to it changes the hash; a
  `..` path (five spellings) hashes the file it reaches in another action, while a path out of the project, the
  quote-then-slash form, a `working-directory` of it and a `cd` to it don't. `tests/local_action_path_placed.rs`
  (mockci): strapi's `$GITHUB_ACTION_PATH/script.sh` and a nested action's own `run.sh` skip on an unrelated commit and
  on another action's script, and rerun when the script they reach changes; a `cd` to the action path runs on every
  commit. `tests/local_action_path_review419.rs` (also on the Windows job), the review of #419: a variable or
  `${{ env.X }}` after a `cd` to the action path, a reached file that sources through `dirname "$0"`, a Python file or
  `make -C ../shared` after the `cd`, the directory leaked through `$( )`, `$PWD`, `$GITHUB_ENV` or a script's `pwd`, a
  non-breaking space, the action path passed in `with:`, a path a script builds after the `cd`, `make -C../shared`,
  `/proc/self/cwd`, and `PATH` or `BASH_ENV` set from an input all make an edit to the file reached rerun the job. The
  action path beside an unplaced `..`, the second review's probes (`github['action_path']`, `dirname`,
  `${GITHUB_ACTION_PATH%…}`, `$D$D`, `$UP` from the calling step's `env:`, `${{ inputs.rel }}` from its `with:`), the
  third's (the path through `sed`, through `$GITHUB_ENV` or an output to a later step, `cd "$GITHUB_ACTION_PATH"`, a
  `working-directory` of it) and the fourth's (a `cd` or `working-directory` into a directory under it, then `$UP` or an
  octal `..`; a `run.sh` that sources a path with `..`; a JavaScript action using `__dirname`) are unhashable.
  `tests/local_action_allowlist.rs`, the fifth's: a Python, Node, Ruby or PowerShell file, a node20 action
  (`module.filename`, `require.main`, a bare `require`), a UTF-16, Latin-1 or binary file, a shell script using
  `${0%/*}`, `${0:-}` or `BASH_ARGV0`, and `$GITHUB_ACTION_PATH//etc/hostname` are unhashable; a shell-only action
  hashes and an edit to its script changes the hash. `tests/local_action_interpreters.rs`, the sixth's: a Python, Node
  or Ruby body in a `.sh` or `sh`-shebang file run by `python3`, `node` or `ruby`, a node20 action whose `main` is
  `index.sh` or a `sh`-shebang `main` (and one requiring a module above the action), a Docker `entrypoint: python3`, and
  bash finding its own file through `caller`, `/proc/$$/cmdline`, `declare -F` (under `extdebug` or `--debugger`) or
  `ps` are unhashable; the same action run by `bash` still hashes.
- `tests/derived_inputs.rs`: changing a script a step runs, a command the job uses, a toolchain pin or the
  `package.json` script that `npm run test` runs (the root's or a sub-package's) makes the job run in mockci, and changing a used command, a named service, a top-level provider block, a local action, a lockfile or the
  `packageManager` pin changes the job's hash; an unused command or service doesn't.
- `tests/docker_build_inputs.rs`: editing the Dockerfile or a file in the context of a `docker build` after a `cd`,
  a `docker buildx build .` (the whole project), a `--file=` Dockerfile, or `docker/build-push-action`'s `context`
  (given, missing, or `{{defaultContext}}:img`) makes the job run in mockci, and a file outside the context doesn't;
  `docker buildx bake` and a named context that isn't a project folder run every time.
- `tests/named_build_contexts.rs`: a change under a named context's folder that the Dockerfile doesn't copy keeps the
  hash and one it copies changes it; each use cigen can't place (`RUN --mount=from=`, `FROM <name>`, an `ARG`, a
  comment, `--parents`, `--exclude`, a glob, a variable, `.`, `..`, a heredoc, another frontend, a build argument
  naming it, a link) hashes the whole folder; one outside the project is unhashable.
- `tests/docker_run_mounts.rs`: editing a script inside a project folder a container is given (`-v`, `--volume=`,
  `-itv`, `$GITHUB_WORKSPACE`, `${{ github.workspace }}`, `./app`, `.` after a `cd`, a mounted file, `podman`,
  `container create`, a `docker run` or `docker build` inside `$( )` or backticks, and on CircleCI `~/project` and
  `/home/circleci/project`) changes the job's hash; `$PWD`, `$(pwd)` and `--mount` make it unhashable (the strict
  reader); an image-only run, a mount outside the project, a named or anonymous volume, a tmpfs and a `-v` after the
  image leave it; a variable source, `--volumes-from`, a climb out of the project, and a folder that may hold the
  checkout (`/`, `~`, `$HOME/work`, `/home/runner/work/…`, on CircleCI `~`) make it unhashable.
- `tests/docker_run_mounts_escapes.rs`: a `..` from outside the project, a folder holding CircleCI's working
  directory, a Windows drive (`-v "D:\a\r\r:/w"`), a quote, apostrophe or `${ }` around or inside `$( )`, nested
  backticks and a committed link out of the project each make the job run.
- `tests/compose_mounts.rs`: editing a file a compose service is given (a bind mount, a build context, an `env_file`)
  makes the job run; named volumes leave it; `-f` from a variable, `include` and `extends` make it unhashable.
- `tests/container_routes.rs`: a job container's `volumes` and `options: -v`, a service's, a top-level service's, a
  `docker://` action's `args` naming `/github/workspace`, `docker cp`, `nerdctl` and `sh -c` or `bash -c` each change
  the job's hash when the file they hand over changes; a copy out, a named volume and a plain `sh -c` leave it.
- `tests/compose_routes.rs`: merge keys, `compose run -v`, `COMPOSE_FILE` from job or step `env:` (read) or from
  `.env`, `--env-file` or a `$GITHUB_ENV` write (unhashable), `.env` and `--env-file` edits, a local bind volume,
  compose in `sh -c` and `$( )`, `nerdctl compose`, `watch`, `up --build` and `build`, a Windows drive and a project in
  a subfolder (#650's review); `COMPOSE_ENV_FILES`, a CircleCI job's `environment`, `rbind` volumes, `-H=` and an
  unknown global option before compose (its second round); a CircleCI image's and executor's `environment` and a
  variable in a volume's driver or options (its third). `tests/compose_env.rs` holds the environment cases.
- `tests/working_directory_inputs.rs`: editing a script a step runs from its `working-directory` (with `..` too, and
  written from `${{ github.workspace }}` or `$GITHUB_WORKSPACE`), a job's, workflow's or the top-level
  `defaults.run.working-directory`, or after a `cd` (several in a row, on one line or several, with a flag) makes the
  job run in mockci, as does a planned workflow with a default working directory; a job with a `cd "$DIR"` always
  runs and `cigen generate` warns about it; a CircleCI run
  step's `working_directory` changes the hash, and a file no word names doesn't. `tests/mockci_defaults.rs`: mockci's
  `defaults.run` (`shell` and `working-directory`, workflow then job then step). `tests/working_directory_places.rs`: a quoted workspace
  beside its path and a quoted target with a space are followed, 50 `cd`s are followed quickly, and CircleCI's home
  spellings of the checkout are the root; a glob, a path out of the project, 70 `cd`s and another CircleCI home path
  make the job always run, with a warning. `tests/working_directory_shells.rs`: directories a script creates (GitHub
  and CircleCI), and the directory after a subshell, `popd` or `cd -`, are followed; a `cd` in a quoted script or a
  substitution, the workspace followed by a variable, an expression or a glob (and CircleCI's checkout followed by a
  variable), a `cd` in a pipeline, a `popd` or `cd -` with nowhere to go, and absolute, home and runner temp paths on
  GitHub make the job always run; backslashes are separators under `shell: pwsh`, `shell: cmd` and a
  `defaults.run.shell` of PowerShell. `tests/working_directory_allowlist.rs`: a `cd` that may not run (in an `if`,
  after `&&`) is followed from both places, as is a `cd ..` after one that may fail and a `||` after a failed `if`; a
  `cd` inside a loop, a function (called or not), a `case` branch, a `{ }` group or the background, an alias,
  `CDPATH`, sourcing a project script, `env -C`, `make -C` and `git -C` make the job always run; redirected `pushd` and `popd`,
  a continued line, comments, a step named after a `cd` and `$(git rev-parse --show-toplevel)` give no warning.
  `tests/workspace_root_dot.rs` (#352): `.` or `source` with no file fails and stays put, so a step value of `.`
  (CircleCI's `persist_to_workspace: { root: . }` and `attach_workspace: { at: . }`, an action's `path: .`) is no move.
  `tests/working_directory_errexit.rs`: with errexit (the default, `bash`, `sh`, `bash -e {0}`) a failed `cd` stops
  the script; without it (`bash {0}`, `sh {0}`, `set +e`, `set +o errexit`) the script carries on where it was; a
  backslash in a `cd` or a `working-directory` on a runner from an expression makes the job always run.
  `tests/working_directory_unreadable.rs`: `eval`, `trap`, `$'cd tools'`, a quote that never closes, a
  function that moves, has a body other than `{ }`, is written with `function` or is named
  `cd`, and more than 16 places make the job always run; a function that doesn't move keeps it skipping, beside a
  `cd` too; a long line is cut short. `tests/working_directory_strict.rs`: the
  sixth review's false skips each run: a here-doc appending to a file (`cat <<EOF >> "$GITHUB_ENV"`) and CircleCI's
  `\<<EOF`, both refused now, a script from `/dev/stdin`, a command word built at run time (`${CD:-cd}`, `$'\x63d'`,
  `c''d`, `{c,}d`, `$C$D`, a substitution, after `command` or `time`), sourcing after `!` or in `{ }`, a piped
  command word under `lastpipe` or zsh, `CDPATH` or `HOME` set however, and a `cd` to an expansion; a continued line
  (`cd\` then `tools`) is read joined and followed, and a piped command word under bash keeps the job skipping. `tests/working_directory_review7.rs`: the seventh review's
  false skips each run: an alias behind `shopt -s expand_aliases`, a `DEBUG` trap, `lastpipe` however spelled, a
  `mapfile` callback, an arithmetic `<<` read as a here-doc, `BASH_ENV` in a job's
  `env:` or written to `$GITHUB_ENV`, a `shell:` that starts elsewhere (`env -C tools bash -e {0}`, on a step or in
  `defaults.run`), and a PowerShell call operator; no PowerShell or cmd script cigen can't read gives a hash that
  survives an edit. `tests/working_directory_refused.rs`: the ninth review's refusals each run: a here-doc (one with a
  spaced delimiter too), a carriage return, `$[ ]`, a no-break space or vertical tab (refused promptly, within a time
  limit), and a path built from a variable (`./$D/check.sh`, `"$D"/check.sh`, `tools/$(…)`); a command parameter's
  default is read, so editing the file it names reruns the job. Round 10 adds a runner's script named by a variable
  or a template (`sh $S`, `bash "${S}"`, `timeout 60 sh $S`, `sh << parameters.file >>`): each always runs, and still
  runs after an edit to the script (`strict/runner.rs`, unit cases in `strict/tests/runner.rs`).
  `tests/command_parameter_values.rs`: a command's parameter is read with each literal a call gives it, of any
  length or none (`apt-get install base << parameters.extra >>` with `extra: ffmpeg libpam-dev` can skip, and a script
  in such an argument is hashed); an argument holding a template of its own stays a value cigen can't see, as do one
  forwarding a calling command's parameter, a null and one holding a heredoc's `<<` (the job always runs; #347).
  A step's `working-directory` (an action's `working_directory`) holding one is placed with each value, and the rest
  of the step is read from each (`steps/value.rs`, `tests/working_directory_parameter.rs`, #695).
  The reader fills a command's text with `cigen::templates::fill`, the single pass the GitHub provider fills it
  with (`plugins/provider-github/src/params.rs`), under CircleCI's rules (its `\<<` escape) on CircleCI; a value
  put in is never read again (`src/templates.rs` unit tests). `tests/command_parameter_passes.rs`: a value that
  builds a template, ends in a backslash, or fills an escaped template on GitHub reads as the text that runs, and
  an edit to the script it runs reruns the job; a changed default reruns; a forwarded parameter always runs.
  CircleCI's single pass isn't proven, so on CircleCI a filled text holding a tag a value built makes the job always
  run. Those tests write the hidden script as a glob (`tools/ch*.sh`), so they fail if the reader reads other text.
  `tests/module_steps_strict.rs`: the ruby module's own `$GITHUB_ENV` write keeps the job skipping,
  the same write with a value cigen can't read in the job's own step makes it always run, and a module parameter
  holding shell syntax (`without`, `path`, `save_branch`) fails generate. Unit tests: `src/modules/plain_parameters.rs`
  (no module puts a parameter into a step unchecked), `strict/tests/review8.rs` (what the eighth review lets the
  grammar read, each with the near miss it still refuses), `strict/env_files.rs` and `steps/matrix.rs`.
- `tests/docs_examples.rs`: every YAML example in the docs (`docs/src/content/docs/`), the case studies
  (`docs/src/content/case-studies/`, drafts included), the compare pages (`docs/src/content/compare/`), the blog
  (`docs/src/content/blog/`) and the README, and the homepage's config, is run through `cigen generate`; examples of
  errors must fail with the error they show. A block titled with a path (` ```toml title="Cargo.toml" `) is a project
  file written into every example on its page. Every file it reads must be an input of cigen's own `test` job.
- `tests/module_scenarios.rs`: a job using the `rust` module installs nothing when it skips, and reruns in mockci when
  a file the module contributes or its parameters change, including, for a crate below the root, the workspace's
  `Cargo.toml` and `Cargo.lock`, a `.cargo/config.toml` in any directory above it, and the root toolchain file, and
  for a crate at the root, a nested workspace's lockfile, config and toolchain file; the generated `--modules-digest` changes the hash, and a
  local `hash --job` without it gives the CI step's hash; unknown modules and parameters fail generation with a fix.
- `tests/module_node.rs`: a job using the `node` module installs nothing when it skips, and reruns in mockci when its
  lockfile, `.npmrc`, `pnpm-workspace.yaml`, a workspace package's `package.json`, `patches/`, a pnpmfile (default or
  named in `pnpm-workspace.yaml` or `.npmrc`), Yarn's plugins or cache, a file `.yarnrc.yml` names (`yarnPath`,
  a plugin, `cacheFolder`, `patchFolder`, including a nested package's `.yarnrc.yml`), the root's package manager
  config, the root `.nvmrc`, a package-level `.node-version`, `engines.node` or its parameters change.
  `tests/module_node_manifest_files.rs`: it reruns when a file a manifest points the install at changes: a pnpm patch
  (from `package.json` or `pnpm-workspace.yaml`), a Yarn `patch:` (relative or `~/`), a `file:` tarball, a file in a
  `file:` directory or npm's bare path, a `link:` or `portal:` package's `package.json`, a tarball a linked package
  names, a workspace member's tarball, a patched `file:` tarball (Yarn's percent-encoded source), or an `exec:`
  script; not when a linked package's source changes outside `inputs`; and every time when a referenced file is
  gitignored. `tests/module_node_link_build_folder.rs` (#1089): a bare path or `link:` into a workspace member's
  gitignored build folder skips and reruns when the member's sources change, since every tracked file of the member
  is hashed in its place (`manifest/refs.rs`, `enclosing_member`); a build folder in no listed member runs every time.
- `tests/module_kache.rs`: a job using the `kache` module sets kache up only when it runs, reruns in mockci when a
  `.kache.toml` or the version changes, and compiles without kache when the action fails after exporting
  `RUSTC_WRAPPER` (mockci's `stub_failing_action`); its CircleCI config uses no pipeline values and the job is still
  planned; only a trusted trigger on `save_branch` saves the store (never `pull_request_target`, `issue_comment` or
  `workflow_run` on `main`); and two jobs save under different keys.
- `tests/module_kache_remote.rs`: with a `remote`, only a push to `save_branch` names the write environment and gets
  its keys and `save-cache: true`; another branch, a pull request, a schedule, and `pull_request_target` and
  `workflow_run` on `main` get the repository's read-only keys; a fork's pull request gets no keys and goes green; a
  change to the bucket, endpoint or prefix reruns the job; a job that sets its own `environment` is refused.
- `tests/mockci_environments.rs`: mockci's environments: an environment named by an expression replaces only its own
  secrets, a name of `''` names none, and a fork gets no secrets.
- `tests/module_placement.rs`: on GitHub and CircleCI, a job step before `- modules: [ruby]` runs before the ruby
  module's install, the skip check runs before both, a skipped job runs neither (on CircleCI the planner leaves it
  out), and moving the marker reruns the job.
- `tests/module_ruby.rs`: a job using the `ruby` module installs only when it runs (with `without` reaching later
  steps), reruns in mockci when `Gemfile`, the lockfile, a version file, `.tool-versions`, `.bundle/config`, a gemspec,
  a path gem's gemspec or a Bundler file above `path` changes, restores the gems it saved on GitHub, and saves them
  only under a trusted trigger (never `pull_request_target`, `issue_comment` or `workflow_run`).
- `tests/module_ruby_groups.rs`: on GitHub and CircleCI, changing `without`, `with`, `only` or `BUNDLE_WITHOUT` in the
  job's `env:` reruns the job and doesn't restore gems installed for the old groups.
- `tests/module_ruby_circleci.rs`: on CircleCI, the job reruns when the image moves to a new Ruby behind the same loose
  pin (`3.4`, `cimg/ruby:3.4.1` to `3.4.2`) without restoring gems built for the other Ruby; a moving tag
  (`cimg/ruby:3.4`) is refused; and `main` never restores a feature branch's gems.
- `tests/module_playwright.rs`: a job using the `playwright` module installs nothing when it skips, and reruns in
  mockci when `playwright.config.*`, the lockfile, `package.json` or its parameters change.
- `tests/module_playwright_debs.rs`: a pull request before
  `main` has a `.deb` cache downloads and saves nothing, `main` saves, later pull requests restore `main`'s and save
  nothing, `main` with the same packages saves nothing, and when the mirror moves `main` saves the new set and reuses
  it next time; a `.deb` for a package not installed is pruned before saving; two jobs with different browsers each
  reuse their own packages on every run.
- `tests/mockci_home.rs`: each mockci job has its own empty `HOME`, `actions/cache` caches paths under `~/`, and a
  path that would reach outside the workspace or `HOME` (`~//etc/hosts`, `~/../x`) is an error.
- `tests/module_services.rs`: a job using the `services` module gets `DATABASE_URL`, `PG*` and `REDIS_URL` for
  `127.0.0.1` and the published ports on the runner, and for the services' names and own ports in a container job, and
  reruns in mockci when a version, an image (a digest), a name, the environment or the list of services changes.
  `tests/mockci_services.rs`: mockci's `job` context for service containers.
  `tests/circleci_step_halt.rs` (#1116, unreleased, on main): a CircleCI job whose step calls `circleci step halt` or
  `circleci-agent step halt` succeeds in mockci, but no later step runs (`when: always` included), so its gate marker
  is never written and `cigen_gate` fails. cigen can't move its steps past a halt, so `validate` warns about a `run`
  step whose own command calls either form, in a job's steps or a command it uses (`circleci_step_halt`,
  `config/circleci_halt.rs`). A halt in a script the step runs isn't seen. mockci's `circleci-agent` shim models only
  `step halt` (`crates/mockci/src/circleci/cli.rs`).
  `tests/docker_restart_warning.rs`: `validate` warns (`docker_restart_stops_services`, `config/docker_restart.rs`,
  #704) when a job with services, its own, a module's or its `github:` block's, uses a step that restarts Docker and
  stops them, in its steps or a command's (named in the warning): `lockyer-labs/github-actions-hacks` unless its
  `docker` input is other than `true` in any case (an expression cigen can't evaluate counts as on), or its `/docker`
  sub-action. cigen can't
  see inside other actions, so only these two are known.
- `tests/command_inputs.rs`, `tests/command_inputs_planned.rs`, `tests/command_inputs_circleci.rs`: in mockci, a new
  command output reruns the job and the same one skips; the steps get the output less one newline; a non-zero exit, no
  output, a timeout and over 1 MiB each run the job every time with an empty variable; under the GitHub planner and
  CircleCI's setup job the job hashes and uses the plan's output though its own run would differ, and a failure in the
  plan runs the job. `tests/command_inputs_hash.rs`: output, `name` and timeout edits move the hash, `explain` shows the
  digest not the output, and replay runs such a job on every commit unless `--assume-fixed-commands`. Unit tests in
  `src/hashing/command/tests.rs` (process-group kill, hand-off), `src/schema/inputs/command/tests.rs` (each refused
  form) and `src/config/command_inputs/tests.rs` (names, Windows). The same command with two timeouts runs apart
  (`each_timeout_is_its_own_run` in mockci, `each_timeout_runs_the_command_on_its_own`); a named output over 64 KiB runs
  the job; `cigen validate` lists `command_reads_job_env` (`command_inputs_hash.rs`, `command_inputs/env.rs`).
- `tests/floating_toolchains.rs`: with a `file://` dist server, a new release of a job's floating Rust channel (the
  default `stable`, `toolchain:` or the toolchain file's `1.80`) changes its hash and reruns it in mockci; a failed
  fetch gives a hash used once; an exact version isn't fetched; `explain` and `hash` agree; replay reruns after a
  release by commit date, `--no-resolve` doesn't, and replay without the release list fails naming `--no-resolve`. No
  test reaches the network.
- `tests/floating_node_matrix.rs`: in a cigen `matrix:` job, the `node` module's `version: '${{ matrix.node }}'`
  resolves per instance (a new 22.x release changes only the `22` instance's hash), each instance's `setup-node` takes
  its own hash step's release, and a GitHub `strategy` matrix value is refused rather than hashed as text.
- `tests/floating_node.rs`: with a `file://` release index, a new release that the `node` module's loose version takes
  in (`.nvmrc` `22`, `lts/*`, `lts/iron`, an `engines.node` range, `version:`) changes the hash, and one it doesn't
  take in, or any release for an exact version or on CircleCI, doesn't; an unreachable index warns and gives a hash
  used once; replay reruns after a release by commit date, `--no-resolve` doesn't, and replay without the index fails
  naming `--no-resolve`. `tests/module_node_floating.rs`: in mockci, a GitHub job reruns when a matching release is
  published, a pass recorded while the index was unreachable is never matched by a later resolved run on the same
  commit, a CircleCI job reruns on a new image tag and not on a new release in the index, setup-node gets the release
  the hash names (and the version file when offline), and a planned job installs the release its plan hashed though
  a newer one is in the index by the time it runs, and records its pass under the plan's hash.
- `tests/scheduled_runs.rs`: a scheduled run (mockci's `OnBranch` event named `schedule`) runs a job that passed with the same hash,
  and pushes after it still skip.
- `tests/modules_command.rs`: `cigen modules list --format json` matches the generated index row for row, `show` gives
  each module's README and documented parameters, the text forms name modules and parameters, and an unknown name
  suggests the closest.
- `tests/module_catalogue.rs`: every registered module has a skill with frontmatter, a README documenting exactly its
  parameters, a golden fixture (`integration_tests/module_<name>/`) for each provider it supports that mockci's parser
  loads, and actions pinned to commit SHAs; the index is generated from the registry
  (`CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`).
- `tests/windows_runners.rs`: a `windows-latest` job skips when its inputs are unchanged, every step cigen generates
  says `shell: bash`, and a commit that only pins LF in `.gitattributes` reruns the job, since its CRLF checkout's
  bytes change while no input's blob does (#302; `hashing::files` checks that LF and CRLF text hash differently).
- Unit tests live beside the code.
- Generated files (`.github/workflows/`, fixture output) are excluded from prettier so they stay exactly what cigen
  writes. Formatting isn't a CI check: the commit hook formats staged files (rustfmt, prettier, biome) and fixes their
  typos. CI's `lint` job (and `task lint`) checks spelling with typos (`_typos.toml` lists the words spelled so on
  purpose), the workflows with actionlint and the scripts in `.github/` with `biome lint` (not `docs/` yet, which has
  lint errors of its own), and the docs build checks every link inside the built site, anchors
  included, with lychee offline; `scripts/tool` pins all three.
- `tests/generated_workflows_lint.rs` (#584) lints every committed fixture's GitHub workflows with the actionlint,
  ShellCheck and zizmor that `scripts/tool` pins (`scripts/tool path <tool>` prints a pinned tool's folder, so the
  test puts ShellCheck on actionlint's `PATH`). actionlint fails on any finding but `unexpected key "command"` or
  `"entrypoint"` for a services section (released actionlint 1.7.12 doesn't know them; rhysd/actionlint PR 645 is
  merged, unreleased); zizmor fails on any `template-injection`, and its other findings, which judge a fixture's own
  config (no `permissions:`, an image by tag), are left alone. Each fixture's workflows are copied into a repository of
  their own, with a stand-in for any local reusable workflow they call that the fixture lacks. So a generated `run:`
  takes every `${{ }}` value through its step's `env:`: the planner's queue run (`CIGEN_QUEUE_RUN`, with the passes
  file under `$RUNNER_TEMP`) and each planned job's lookup or hash (`CIGEN_PLANNED_<n>`, by the job's place in the
  plan), the services step's host and port (`CIGEN_HOST_<n>`, `CIGEN_PORT_<n>`) and the Playwright prune step's key
  prefix (`CIGEN_DEBS_PREFIX`). The services and Ruby steps write `$GITHUB_ENV` and `$GITHUB_OUTPUT` once each, in a
  `{ …; }` group; `shell_quote` uses double quotes, with `` ` ``, `$`, `"` and `\` escaped, for a value holding a
  backtick or `$` (a plan reason naming a key).

## Known problems

1. **Derived inputs err towards running but have gaps.** Files that a named script mentions aren't followed. Paths in
   steps are looked up from the root and from each directory the step may start in (its `working-directory` or a
   CircleCI run step's `working_directory`, GitHub's `defaults.run.working-directory`, every directory the script may
   reach, existing or not, and each `cd` target from any of them into directories that exist). The script is followed as
   the shell runs it, over a set of places (`src/inputs/steps/follow.rs`): `&&` and `||` run a command only where the
   one before succeeded or failed, `if` branches start where their condition went, a `cd` that may not run leaves the
   script in both places, errexit (the step's shell, `defaults.run.shell` or the runner; `set +e`) decides whether a
   failing command stops it, and subshells, `pushd`, `popd` and `cd -` are modelled, with shell quoting, backslashes as
   separators under PowerShell or cmd, and `${{ github.workspace }}`, `$GITHUB_WORKSPACE` and the CircleCI job's
   `working_directory` in its spellings as the root. Every step's `run` or `command` goes through a small strict grammar
   that reads all of it or refuses it (`src/inputs/paths/strict.rs` and `strict/`), on the text normalized as the shell
   reads it (continued lines joined, CircleCI's `\<<` as `<<` and a template such as `<< parameters.x >>` as a variable;
   `src/inputs/paths/guard.rs`). `guard::lines_joined` follows single and double quotes, comments and `$( )` and
   backticks (#794), and stops joining at an ANSI-C quote, a `${…}` with a quote, escape or expansion inside, a
   here-doc, a `case` inside `$( )` or an open quote. Before the grammar, `guard::MOVE_WORD` refuses a move word (`cd`,
   `source`, `eval`, `call` and the rest) only where the shell may read it as a whole command word: after the start, a
   blank, an operator, a bracket, a quote, `=`, `<` or `/`, and before the end, a blank, an operator, a closing
   bracket, a quote, a redirection or `(`. A `-` or `.` on either side, or a `/` after it, makes it part of a longer
   word (`my-cd-tool`, `cd.sh`, `/opt/source/x`), #941. The grammar is an allow-list: plain commands and literal words,
   single quotes (under bash and sh), double quotes with POSIX escapes, `$NAME`, `$( )` and read-only defaults
   (`${NAME:-word}`) in arguments, lists, pipes, `!` before a command that doesn't move or set an option (where a
   command starts, or after
   `time` and its options; anywhere else it's an argument, such as `test ! -f x`, read like any other word), `if`,
   subshells (after `!` only when nothing in one moves, since errexit is off there: `strict/subshell.rs`, #431), output
   redirections, `set` with errexit and its kin, positional parameters after `--` that don't expand
   (`set -- tests/*.rs`, #553; `$1` and `$@` stay values cigen can't see, and `sets_errexit` stops at `--`), `exit`,
   `cd`, `pushd` and `popd`, and
   `echo NAME=value` into `$GITHUB_ENV` or `$BASH_ENV` when NAME can't change how a later script starts or moves and the
   value expands only runner directories (`strict/env_files.rs`), or, into `$GITHUB_ENV`, a value starting with a
   literal `http://` or `https://` whose other expansions are `${NAME%%[!CLASS]*}` with CLASS of `0-9`, `A-Z`, `a-z`,
   `.`, `_`, `:` and a final `-` (`lex::trimmed_class`, `env_files::url_assignment`, #586; the lexer reads the trim
   anywhere as a value cigen can't see, `tests/env_url_values.rs`), and a fixed `unset NAME...` (or `unset -v`) into
   `$BASH_ENV` of plain names `variable_changes_commands` doesn't hold, nor `LD_*` (#801; a compose variable it names
   is then a value cigen can't see, as any step text naming one makes it). Loops, `case`, `{ }` groups, functions and `&` are
   read in full and accepted only when nothing inside moves or sets an option (`strict/compound.rs`). Three common forms
   are proven harmless where they stand (`strict/proven.rs`, #613): `sha256sum -c` and its kin after a pipe from `echo`
   of a checklist whose every file is under `$RUNNER_TEMP` or `/tmp` (`proven::checklist`,
   `Parser::piped_checklist`; the check reads those files, so one in the project would go unhashed),
   `command -v`/`-V` (read as `type`), and `$RUNNER_TEMP` at the start of a glob-free argument to a literal
   project script (`known_place`, left out of the built-path, directory-option and unseen-value checks). A
   checksum tool with no argument (or `shasum -a <bits>`) is read after any pipe (`programs::hashes_piped`, #771): it
   opens nothing, and `-c`, a file or any other flag still refuses. A reader
   (`proven::READERS`: `cat`, `grep`, `head`, `tail`, `wc`) may take such a path too, when the step itself emptied and
   wrote that file earlier from what isn't a download (`strict/logs.rs`, `Parser::logs`: a `>`, `&>` or `>|`
   redirection, `Redirect::truncates`, or a `tee` without `-a`), and a `tee` may write one (`proven::temporary_path`). The write must always run
   (`Parser::conditional`, raised by `Parser::maybe` after `&&` or `||`, in a `case`, a `while` or `until` loop, a
   function's body and a `for` loop over anything but literal words, and any `if` frame); a background command blocks
   every log until the step ends (`readable_logs`). A download, or a function's output, feeds every later command of its
   pipeline, and one inside a group or a function's body feeds the pipeline around it (`Parser::pipe_feeds`). A write there still leaves only readers and commands that run nothing after it.
   `docker run -v "$PWD/…"` stays refused: the container may run project scripts. It refuses a
   carriage return, whitespace other than spaces, tabs and newlines and `$[` before it reads anything (`strict/lex.rs`),
   any here-doc (`strict/lex/redirect.rs`: where its body ends is something bash and a reader can disagree on),
   a checksum check of a checklist cigen can't follow (`strict/checksums.rs`, #620: `sha256sum -c FILE`, `-c < FILE`,
   `{ sha256sum -c; } < FILE`, through a wrapper or not; the check reads the files the list names, unhashed; #637
   adds `sha3sum`, `b3sum`, `xxhsum` and every `rhash` check), a signature check that names only the signature
   (`strict/signatures.rs`, #637: `gpg --verify x.asc`, `--verify-files`, `gpgv x.asc`, a bare `gpg x.asc`; gpg reads
   the data file the signature's name points to),
   a value cigen can't see where it may name a script (`strict/expansions.rs`: a variable, command substitution,
   template or glob other than the workspace root, or a `$` or backtick in quoted text another program may expand, such
   as `bash -c 'sh $0' x`, anywhere but an assignment, an output target or the arguments of a command that runs nothing:
   `echo`, `printf`, `test`, `[`, `[[`, `true`, `false`, `:`, `exit`, `return`, `set`, `rm`, `mkdir`, `touch`,
   `basename`, `dirname`, `sleep`, `tee` (not its target, but for `"$GITHUB_STEP_SUMMARY"`, `"$GITHUB_OUTPUT"`,
   `"$GITHUB_STATE"` and a literal path under `$RUNNER_TEMP`), `cd`, `pushd` and `popd`, and, quoted and only as the value of a named harmless option, on an
   allow-list of programs whose arguments never name a script, `strict/programs.rs`: `cargo` `build`, `test`, `check`,
   `clippy`, `fmt` and `doc` (`--target`, `--features`, `-p`, `-j` and the like), `go test` and `go build` (`-run`,
   `-tags`, `-o` and the like, with one dash or two), `curl -H` and `-o`, and `docker login -u` with `--password-stdin`,
   plus a quoted argument of `rustup target add`, `rustup component add`, `git ls-files` and `docker push` or
   `docker image push` (unreleased, on main; not `tag`, which names an image for a later `run` or `FROM`), and of
   `xcrun simctl` `boot`, `bootstatus`, `shutdown`, `erase` and `list` (unreleased, on main, `SIMCTL_DEVICES`, #1109;
   every other `xcrun` tool, such as `xcrun swift "$f"`, and every other `simctl` subcommand stays refused); an
   unquoted value, which
   splits, a value standing as an option or a positional argument, and every other option are refused; a command
   substitution's commands are read as the step's own by `record_substituted`, on every path a simple command takes, so
   a value in one counts where it stands there, #431), a command after a `|` other than one that runs nothing, a filter
   that runs nothing it reads (`cat`, `grep`, `head`, `tail`, `sort`, `uniq`, `wc`, `cut`, `tr`, `jq`; a `jq` with a
   library path, a short option cluster with `f` or `L`, an unseen program (`jq "$PROG"`; the program is the first
   positional argument past the options' values, as in jq 1.6 to 1.8's `main.c`) or the word `import`, `include` or
   `modulemeta` in its arguments is refused, `gojq` and `jaq` with any `-f` or unseen argument too, and a `-f` program
   file is read by the step walk, which runs the job every time for one holding such a word or not hashed:
   `strict/jq_modules.rs`,
   `Placed::JqProgram`, #1096, `tests/jq_module_load.rs`), an inline
   program `strict/inline.rs` proves only filters or prints, all of it quoted (`inline::proven_filter`, whose `$` and
   glob characters don't count as unseen either, #431), the single-quoted program or pattern of `grep`, `jq` or `tr`
   (`strict/program_text.rs`, #1095: a `-e` value or the first operand past the values of `-A`-style and `--include`-style
   options (`GREP_VALUED`; `--color`'s value is optional, so not it), never with `-f`; jq's program found by `jq_modules::program_at`, and a jq command that may load a module refused whole
   by `jq_modules::refused`, #1096; a `Word::single_quoted` word only;
   its files still named and hashed, `tests/quoted_filter_args.rs`), `xargs [-0] [-r] [-n N] rustfmt`, `xargs -0 [-r] rm` with only
   delete options straight after one simple, confined `find … -print0` that isn't a function (below), or
   `docker login --password-stdin`, since a pipe may
   carry a script's name or text (`echo $S | xargs sh`, so `curl … | sh` always runs: a remote script is an input cigen
   can't hash), an expression or template in single quotes (GitHub and CircleCI put its value in before the shell runs),
   a `~` other than `~/` (`~+`, `~-`, `~name`), a here-string, arithmetic but a number (`strict/lex/number.rs`:
   arithmetic on literal numbers and `$(nproc)`, and on the counter of a `for` over literal numbers inside its body
   when nothing there sets it again, calls a step function or the step declares a nameref (`strict/counters.rs`,
   `lex::tokens_counting`), read as `${#}` and accepted only as the value of an option that takes a
   count, `-jN` or `--jobs` and the like for any program, `-n` and `-P` only for `xargs`, `pytest` and the
   `parallel_tests` commands (`PROGRAM_COUNTS`), never after a shell or interpreter, a versioned name included
   (`python3.12`), `expansions::number_value`, or in a `$GITHUB_ENV` line; a typed `$?` or `$#` isn't one; `guard` reads
   it as `1`), a variable in pytest's `-m` or `-k` expression but a plain `$NAME` or `${NAME}` in double quotes, `-m`
   or `-k` alone or glued, not after `--` or an option that may take it, run as `pytest`, `py.test`,
   `python -m pytest` or `uv run pytest` (`strict/pytest_expr.rs`, #870; never `${CIGEN_TEMPLATE}`), `compgen` but
   exactly `compgen -G '<glob>'` with the glob quoted and relative to the project
   (`expansions::lists_files`), whose glob the step walk adds to the job's patterns, so whether a tracked file matches
   moves the hash: the reader records each one it accepts, in a substitution too, in `Carried::listed`, and `explain`
   labels them "listed by `compgen -G`" with the step, `steps/step_patterns.rs`), a move in a pipeline, a command
   word that expands, an expression other than the workspace (a `${{ matrix.<key> }}` whose values cigen knows from
   `strategy.matrix` is put in first, and the step read once per combination, at most 64: `src/inputs/steps/matrix.rs`;
   a key only `include` entries set is read with each entry's value, and a key a combination may not set is read
   empty too, as GitHub puts it in, #606, `tests/github_matrix_include.rs`; one from `fromJSON` or an expression
   stays; then an expression that picks between plain
   literals, `c && 'a' || 'b'` or a chain of `&& '<non-empty>'` terms ending in a literal, is read once with each,
   since its value is always one of them, on GitHub only, the matrix instances and literals together at most 64 reads
   of a step, #467, `src/inputs/steps/conditional.rs`, `tests/expression_operators.rs`; still refused though safe:
   `(c && 'a') || 'b'`, a literal with a space, an empty literal after `&&`, a conditional in `working-directory:`; an
   expression whose value is a plain token, `github.run_id`, `run_number`, `run_attempt`, `sha`, `job`, `event_name`,
   `job.check_run_id`, `runner.os` and `runner.arch`, is lexed as a value cigen can't see, and may also stand in a
   write's file name, `cp`/`mv`/`install`'s last path (`expansions::token_destination`, never with `-t`) or a
   redirection in the project, which `targets::named` names with a placeholder token and `written.rs` counts as a write
   cigen can't follow, so only a command that runs nothing may come after it, #431),
   a backslash escape, commands that change how
   later ones run or run other code (`strict/checks.rs`: `eval`, `source`, `alias`, `trap`, `shopt`, `mapfile`, `exec`,
   `command`, `builtin`, `kill` and others; on CircleCI alone, a step's first command that is exactly
   `source $BASH_ENV`, `source "$BASH_ENV"`, `. $BASH_ENV` or `. "$BASH_ENV"` on its own line, in a step whose shell is
   bash, is blanked before the step is read, since bash read the file before it: `steps/bash_env.rs`, #918, not when
   the job's `circleci:` sets `shell` or `executor`, nor after an earlier step that may have put more than the
   grammar's `export` and `unset` lines in the file: one read leniently, trusted or in a job that isn't strict, whose
   script mentions `BASH_ENV`, or one that may write an environment file cigen can't read (`Writer::left.env_file`),
   since sourcing `cd sub` or `export PATH="$PATH:x"` twice isn't a no-op. In an image without bash, CircleCI falls
   back to `/bin/sh`, which doesn't read `$BASH_ENV`: the variables in the file still come from steps cigen hashed,
   so the step reads the same; `tests/circleci_bash_env_reread.rs`), `set` options beyond errexit's kin, a variable `cd` reads (`CDPATH`,
   `HOME`, `OLDPWD`, `PWD`, `DIRSTACK`), a startup or shell-setting variable (`BASH_ENV`, `ENV`, `PROMPT_COMMAND`,
   `SHELLOPTS` and others), any other mention of `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` (and a file a step names
   that mentions one sets `Carried::env_file` (unless it's a file the step names whose every mentioning line reads alone
   as a step's own write, `strict/script_writes.rs`, `Scan::reached_named`, #586: its names are still followed, a guard
   `if [ -n "${GITHUB_ENV:-}" ]; then`, a check that it's set (`: "${GITHUB_ENV:?}"`, `SET_CHECK`, a literal message
   only, read as `true`) and a one-line brace group with one redirect read in steps too through
   `env_file_shapes` in `guard::normalize`, and an alias, an `echo` function, `enable`, a heredoc, a continued line, `${!` or a mention of `RUNNER_TEMP` or `_runner_file_commands` keep the search; `env_file_mentioned` is set, `tests/script_env_writes.rs`), after which later steps read as after an unseen write,
   `Why::AfterScriptEnv`, #523, `steps/env_files.rs`, `tests/script_env_files.rs`: a text search of the files a step
   names for the three names (leaving out one the step's script names only as an argument of a read-only command,
   `strict/read_only.rs`, #775: `cat`, `cp`, `grep`, `head`, `tail`, `wc`, `diff`, `cmp` in a pipeline of those alone,
   and the value of a `cargo` or `cross` `--manifest-path` before any `--` (#1088, `tests/cargo_manifest_path.rs`),
   every raw occurrence counted and decided by the paths a word resolves to from each directory, links followed, so `cat
a; sh ./a` runs `a`; one set for both searches, `env_files::only_read_paths`, `tests/read_only_file_scan.rs`), a file
   that isn't text counting as a match, followed through every name each holds (the
   seen set bounds it), a script's own directory resolved, a nested script by an unseen directory refused, the files of
   a task runner the text runs in each directory it names (a makefile only for the recipes the text's `make X`
   reaches, with every line make reads as it parses the file, and whole on any form it can't read:
   `env_files/make_goals.rs`, `env_files/make_narrow.rs`, `tests/env_file_make_targets.rs`; only the first of
   `GNUmakefile`, `makefile` and `Makefile` that exists), and a local action's steps read in order, nested ones
   included (#529, `steps/env_files/scan.rs`, `tests/env_file_reach*.rs`); a local action after such a write, or its own
   step after one, is unhashable; every file is read as UTF-8 or Latin-1 and, with a NUL, as UTF-16 LE and BE at both
   alignments (`env_files/bytes.rs`), each reading searched and followed, a word looked up only when its last part is a
   part of a listed path (`cache::names`), and a non-UTF-8 file counts when named (`tests/env_file_bytes.rs`,
   `tests/env_file_views.rs`); a data file that another file's text only mentions is searched by its own text and
   not followed (#780: Markdown files, by extension; now every data file,
   `scan/data.rs`: an allowlist of extensions (prose, patches, tables, lock files, images, fonts), prose names
   (`CHANGES`, `LICENSE`, `README`), `CODEOWNERS` at the root, `.github/` or `docs/`, and config extensions except `RUNS_COMMANDS`, with no `#!`, not git's mode 100755,
   not a link or in a submodule; every other file is a program; `tests/env_file_data_files.rs`) when every line naming
   it is a comment line (`reach::comment`: `#` or `//` after leading blanks); one named on any other line is
   followed (`tests/env_file_markdown.rs`). Since #793 that rule holds for shell and every other text, but in a
   Python, Ruby, JavaScript or stylesheet file (`scan/mentions.rs::CODE`) only a line holding a word that may run the
   doc (`mentions::RUNNERS`, or `.` as a command) runs it, unless the file holds anything that may run text or a file by
   a value on another line (`mentions::RUNS` as substrings, `system` and `load` where a word starts, `exec` anywhere but,
   in Python and Ruby, in `execute`, `executable` and `execution`, a backquote or a `"|"` or `'|'` pipe open outside Python, JavaScript, TypeScript and
   stylesheets, each read with Python's and Ruby's whole `#` lines left out unless they hold `{`): then the
   comment-line rule. A `package.json`'s names under its data keys (`mentions::DATA_KEYS`, and
   `pnpm.overrides`), and a `pnpm-workspace.yaml`'s (`mentions::WORKSPACE_DATA_KEYS`), that no other key names are
   mentioned the same way (`Facts::mentioned`, `MENTION_KEY`), one hop:
   searched by their own text, not followed; an unknown key or one that isn't JSON is followed
   (`tests/env_file_mentions.rs`). Since #816 a package manager's `package.json` (`runners.rs`) is read for the
   scripts the text's commands run (`npm.rs::select`: `exec`, `dlx` and `npx` none, `run x` x and its hooks, the
   lifecycle subcommands theirs, a run in every member theirs too (#570: pnpm's `-r`, npm's `--workspaces`, `yarn
   workspaces foreach` with its flags and `run`), anything else and `--filter`, `-C` or bun's `-r` every script),
   marked on the path
   (`npm::with_selection`, held apart in the cache) and narrowed in `Scan::facts` (`npm::narrowed`: a script a kept
   one runs by name is added; `file:` or `link:` dependencies, a script that isn't a string or a runner cigen can't
   name read it whole). In JSON only a string value is read as a command (`npm::select_in`), and a
   comment line is skipped only in its file's language and never in a string over lines (`npm::syntax`). The
   workspace's members (`npm::members`, every `package.json` under it when a glob doesn't
   parse) get the same selection, and the `CONFIG` files in the step's directory and above are followed whole
   (`tests/env_file_npm_scripts.rs`). A nested script's names and runners resolve from its own directory, the
   root and each
   directory the step runs in, which key the facts held per snapshot (`env_files/cache.rs`), and a directory a file it
   reads moves into (`cd`, `pushd`, `-C`, `--directory`, `--prefix`, `--cwd`, `--dir`, `--chdir`, `--cd`, sudo's `-D`:
   `env_files/moves.rs`) joins them, the search starting again until none is new (any `$`, backquote or leading `~` in a
   `cd` target refuses but `$PWD` and `$(CURDIR)`, and `$INIT_CWD` in a `package.json`, unless the text assigns one; a
   literal option value counts for any program, a computed one refuses for any program (no non-mover list: functions or
   aliases fooled it, #556 round 10) but an archive extractor's `-C`/`--directory` (`tar`, `gtar`, `bsdtar`, bare or a
   system path, with no function, alias, `eval`, `source`, `.`, `hash -p`, `enable` or earlier or looped bare `PATH`
   word in the text, `moves/extractors.rs`, round 11), or `--prefix` of npm's `install` and the like with `-g` or of
   `yarn global`; `cmake -E chdir` moves; a trailing backquote is stripped only when a substitution (not escaped or
   single-quoted) opened before the word; in a binary file a computed target is dropped only in a command holding
   control bytes or U+FFFD before its comment, literal moves followed; options before a `cd` operand are skipped); a
   documentation file a script reaches is read whole, prose included (rounds 12 and 13 tried reading its code alone; the
   review found every judge of where a doc is mentioned unsound, so cigen's own changelog check moved to a job of its
   own that always runs; follow-up: mark that step with `trust_inputs` once #626 lands); a file inside a submodule, as
   written or through a tracked
   link, counts as a write (`tests/env_file_chains.rs`); a file reached through a task runner's files (a `Makefile`, a
   `Rakefile`, `lib/tasks/*.rake`, a `justfile`, a `Taskfile.yml`, a `package.json`, and what they name) counts only by
   its text, never for a computed path or move, and what it names literally beside one is still read (`links` and
   `moves` list it with a flag); a task file's directories are literal (`own_dirs.rs`, #705): make's `$(CURDIR)` is
   the directory make runs in (`runners.rs` marks each makefile it finds with it, and an included makefile carries the
   mark; a makefile reached any other way leaves `$(CURDIR)` computed), and Ruby's `__dir__` in a Rakefile, `.rake` or
   `.rb` file is that file's directory, in a string and as the base of `File.join` or `File.expand_path` with literal
   parts (`tests/task_runner_dir_paths.rs`); any other computed form stays a computed path
   (Discourse's `lib/tasks/autospec.rake` ran a dev script that `cd`s to a computed directory, and every `bin/rake`
   step was refused; `env_files/scan.rs` caches that reading apart from the strict one,
   `tests/env_file_task_runner.rs`); an interpreter's own move (`os.chdir`, `process.chdir`) isn't
   seen; compressed files and UTF-32 aren't searched; it misses a built name, a glob, an interpreter's import by
   name and the runners the docs list; a route to more files it can't name counts as a write
   (`env_files/scan/unseen.rs`, #570: make's pattern `include`, a Rakefile's `Dir[]`, just's `mod`, turbo, nx and
   lerna as a word before another, any script line naming `$0`/`${0`/`BASH_SOURCE` but a comment or a plain
   `echo`/`printf` message, a `.`/`source` of a path with `$` or a backtick outside `$HOME/`;
   a makefile value from `$(shell)`, `$(file <)` or `!=` a recipe or a command may run, or a computed
   name with one, `scan/make_shell.rs`, #992;
   a pipe into a shell or an interpreter, computed stdin for one, a non-literal `eval`, or a substitution or a variable
   as a command or a script (Ruby, Python, JS and Perl: pipes and shell scripts only), `scan/computed_runs.rs`, #994,
   with backslash-continued lines joined first (`continues`: an odd run of trailing backslashes on a line with no `#`;
   a makefile is joined after `$$` reads as `$`; heredoc bodies aren't joined);
   `$(MAKE) -C sub` is followed to `sub`'s makefile, `tests/env_file_followed_runs.rs`). Names match
   in any letter case, and a file name in another case leads to each case match (`Scan::case_matches`, the `lowered`
   map in `cache.rs`), except in a job whose every run is on a GitHub-hosted Linux runner or a CircleCI cloud Linux
   executor, whose workspace is case-sensitive (`steps/case_platform.rs`, `Job::github_hosted_linux`,
   `tests/env_file_case_platform.rs`; a self-hosted runner's workspace may fold case, so it follows them); a quoted name holding a space is followed in `reach.rs`; `tests/env_file_unseen_reach.rs`), a change
   to `PATH` or a `$GITHUB_PATH` line that may name a project directory
   (only runner directories and absolute paths under a system or home directory may join it, read with `.` and `//`
   dropped, never a `work` under a home directory or a `_work`, `strict/path_var.rs`; `PATH=tools:$PATH`,
   `printf -v PATH`),
   `::add-path::` and `::set-env::` in any letter case
   and `ACTIONS_ALLOW_UNSECURE_COMMANDS` in an `env:` or `$GITHUB_ENV` (#532, `steps/shells.rs`), a change to a
   variable the runner sets (`GITHUB_WORKSPACE`, `RUNNER_TEMP`, GitHub's output files), a variable that makes a program
   run another one or load files set to anything but a program by name or a path outside the checkout, or named without
   a value (`strict/wrappers.rs`: programs such as `RUSTC_WRAPPER`, `CC_<target>`, `CARGO_TARGET_<triple>_RUNNER`,
   paths such as `CARGO_HOME`, `GOENV`, `GOWORK` (only a value the `go` module resolved in an `env:`),
   `LD_PRELOAD`, `APT_CONFIG`, a language's load paths such as `CLASSPATH`, `JAVA_HOME`, `GEM_PATH`, `PHPRC`,
   `LUA_PATH` (and `LUA_PATH_5_4`), `R_LIBS`, `ERL_LIBS`, `DOTNET_STARTUP_HOOKS` and `PKG_CONFIG_PATH` (#592), flags
   such as `RUSTFLAGS` (no `@argfile`), `CFLAGS` (no `-B`), `NODE_OPTIONS` and `MAKEFLAGS`, JVM and BEAM options
   (`Kind::Options`: `JAVA_OPTS`, `JAVA_TOOL_OPTIONS`, `MAVEN_OPTS`, `MAVEN_ARGS`, `ERL_AFLAGS` and the rest, where a
   separate word must be a flag or a path outside the checkout, and a `-D` property ending in `path` or `dirs` a path
   outside it: `tests/load_path_variables.rs`), and `GIT_CONFIG_*`, `LUA_INIT` and `PERL5DB`), any variable a program can read (`env:`, `$GITHUB_ENV`,
   `export`, `env`, one set for a command: `strict/exports.rs`) set to a script, module or library that may be in the
   checkout (by its extension, or a file whose extension is a value cigen can't see: `tools/a.${{ vars.EXT }}`,
   `deploy.$EXT`, `wrappers::unseen_extension`, #661; the name before that dot must be a plain file name with a
   letter, so a version isn't one, while `release.${{ github.run_number }}` is refused, failing closed; one with no
   dot, such as `tools/a${{ vars.SUFFIX }}`, isn't seen), any command but one that runs nothing or a filter, and any command substitution, after a write to
   anything but GitHub's runner files, a device or a log or report in the project outside the config directories
   (`strict/written.rs`: an allow-list by extension, so `$RUNNER_TEMP`, `/tmp`, home, scripts and every config file
   count; loops and functions are read again with their writes known, and a function defined before a write isn't
   called after it; after a log or report, a substitution only when it names that file) or after a copy, link, move,
   download, extraction, `sort -o`, `uniq IN OUT`, `shuf -o`, `iconv -o`, `find -fprint`, `openssl -out`, `split`,
   `cpio`, a compressor without `-c`, `python -m zipfile`, work-tree git command or inline program that writes
   (`sed -i`, `awk` with a `>`: `strict/writers.rs`), any of those or a redirection, `tee`, `dd of=` or other write
   naming `.git`, `.cargo`, `.bundle`, `.config` or `.husky` (`strict/written.rs`, #499), each read by the program the
   command runs whatever its spelling (a path, a wrapper such as `env` or `sudo`: `strict/unwrap.rs`; a wrapper's option
   cigen doesn't read is refused), the same for each program named among the
   arguments of a command not known to run none of them (`flock lock cp …`, `taskset -c 0 git config …`,
   `bundle exec cp …`, a quoted name read unquoted; a package manager is trusted only when its first word that isn't an
   option is a subcommand on its own table, matched exactly, and no word is `exec`, `run`, `x` or `dlx`, so `npm exe`,
   `bundle e`, `pnpm --silent exec` and `corepack pnpm exec` count, and a build tool's words are targets:
   `strict/wrapped/managers.rs`, which also refuses `cmake -E` but for commands that run nothing, go's `-exec`,
   `-toolexec` and `-vettool`, cargo's `--config`, a gh shell alias (`--shell`, an expansion starting `!`,
   `gh alias import`), maven's `exec:` goals, apt's `-c` and an `-o` outside a short list in any case (`--Option`),
   npm's `--script-shell`, `--node-options`, `--userconfig` and `--globalconfig`, abbreviated too (`--node-opt=`), only
   up to the program of `pnpm exec` or `pnpm dlx` right after the command (`managers/pnpm.rs`); each later word a wrapper
   runs, its `@version` dropped, gets the same checks as a program of its own (`Parser::record_wrapped`), and
   `npm config set` of a key outside a short list (the command read as npm reads it: `c`, or a prefix such as `conf`,
   after any option's value), helm's `--post-renderer` and pacman's `--hookdir`, while `bun exec` is read as a shell's
   text; a function named like a writer is checked as the writer too, and functions defined in nested text stay there),
   and for text another shell runs (`sh -c`, `flock -c`, `script -c`,
   `--command=`, a command substitution in any word, a `for` list, a `case` word or a `case` pattern included (#499)),
   which the same grammar reads as a script of its
   own with the step's state (`record_text` in `strict/nested.rs`), so every rule here applies there too; an inline
   program cigen can't read positively (`strict/inline.rs`: a `sed` script of filter commands, an `awk` program with no
   `system`, pipe or `@`, and a `python -c`, `ruby -e` or `node -p`/`-e` that is one print of literals and names are
   read with no option after the code; any other, `perl -e`, `php -r`, a versioned name (`ruby3.3`), `osascript -e`,
   `tsx -e`, `Rscript -e`, `lua -e` and PowerShell's `-Command` included, may run a script cigen never sees), an
   `awk` program that writes a file from its own text (`strict/inline/awk_program.rs`, #610: a `>` inside `{ }`,
   outside parentheses, strings and regular expressions, so `print > "f"` and `printf … >> f`; a string or regular
   expression that never closes counts as one, and so does a `/` after neither an operand nor one of `( , ~ ! { } ; &
   | ? : =`, a newline or the program's start, where cigen can't tell division from a regular expression (`x++ / 2`); `Why::AwkWrite`, in `LEAVES_OUTSIDE`, so a job that isn't strict
   doesn't set it aside either, since cigen can't tell where the file lands; a `>` in a pattern or in parentheses
   compares and is read as before), a
   database client's option or SQL outside a short list (`strict/wrapped/sql.rs`: no backslash, no line starting with
   `.`, no `COPY`, `PROGRAM`, `system`, `pager`, `tee`, `source`, `OUTFILE`, `edit`, `writefile`, and only common
   options in full, so `psql -f`, `psql -o` and `sqlite3 -init` are refused; mysql's `-p` takes no separate value; a
   double-quoted `$NAME` in the client's words takes the value of a plain literal in the most specific `env:`, on a
   GitHub-only config, in a job whose `container:` sets no `env:`, before any action or step naming `$GITHUB_ENV` or `$BASH_ENV`, when the step's text names it only
   as an expansion: `steps/sql_env.rs`, `Rules::sql_env`, `sql::known_word`, #980, `tests/sql_env_values.rs`), an
   option of tar, rsync, ssh, scp or sftp outside a list (`strict/writers/options.rs`: `--to-command`,
   `--checkpoint-action`, `-I`, `rsync -e` but `ssh`, ssh's options after the host too, an `-o` key outside a short
   list, `-F`, `-I`, `scp -S`, `-D`, `sftp -b`), a wrapper's long option abbreviated or outside its list
   (`env --split-string=`, `sudo -s`, `-i`, `-D`), a git subcommand outside a list (`strict/git/subcommands.rs`:
   `difftool`, `filter-branch`, an alias) or an option of one that runs a program (`rebase -x`, `bisect run`, `grep -O`,
   `archive --exec`, `push --receive-pack`, `submodule foreach`, a long option git would take for one, abbreviated:
   `--templ=`), any git command (or `hub`, `gh pr checkout`) after a command that may install
   hooks, in the step or an earlier one, both unwrapped, and through any program not known to run none of its
   arguments (`flock`, `taskset`; `strict/hooks.rs`, `Carried::hooks`, `wrapped.rs`, #533: `pre-commit install`,
   `husky`, `lefthook install`, `simple-git-hooks`, through `npx`, `uvx`, `poetry run` and others, any package manager
   command but `--ignore-scripts` installs; the node module's install, a local action's steps, `pnpm/action-setup`
   `run_install`; `npm version` and `yarn version` count as git (npm, pnpm and bun: any `vers`/`veri` word, unless the
   command word after options of known arity is `run`, `run-script`, `rum`, `urn`, `view`, `v`, `info` or `show`;
   yarn: the word `version`; `hooks::command_word`, #574); not a script or Makefile that installs, a third-party
   action that commits, a release tool that runs git itself, or `cargo-husky`; `tests/git_hooks_installed.rs`),
   a `git config` option outside its own table (each resolved, abbreviations and the
   value it takes included, so `--comm get` is `--comment get`), a `git config` or `git -c` key outside a short list
   that runs nothing
   (`core.hooksPath`, aliases, pagers), and the same keys in `git clone -c`/`--config`, a `--template` for clone or
   init, and `--upload-pack` (`-u` for clone, `--exec` for `ls-remote`), a git option before the subcommand outside a
   short list (`--git-dir`, `--exec-path`, `--namespace`: `strict/git.rs`), a build tool (`make`, `cmake`, `ninja`,
   `just`, `task`, `rake`, behind a wrapper or a path too) after any write, a log included, since a committed build file
   may include it, a write to anything but a log while a background command may still run, a program that runs what it's
   given (`sort --co…`, `go … -modfile` (whose `.sum` cigen doesn't see),
   GNU's abbreviations of
   `--compress-program`, `find -exec`, `-execdir`, `-ok` or `-okdir` but a confined delete (#434,
   `strict/deletes.rs`: start paths relative and literal, no `..`, no `-L`/`-H`/`-follow`, only name, path, type and
   depth tests (a quoted glob allowed as `-name`, `-iname`, `-path` or `-ipath`'s pattern; an unquoted one, which
   `Word.glob` marks, still refused; `strict/patterns.rs` reads the pattern), `-delete` (which must be confined too:
   `Why::FindDeletesUnconfined`), and each `-exec`/`-execdir` exactly `rm [delete options] {} +` or
   `;`; a `{}`, alone or in a word, lexes as text, as does any group of plain characters without a comma or
   `..` (`-I{}`, `{name}`, `strict/tests/plain_braces.rs`), not in PowerShell, and a lone `\;` as the word `;`; tested by `strict/tests/review434.rs` and `tests/find_deletes.rs`),
   `run-parts`, `parallel`, and any `xargs` but `xargs [-0] [-r] [-n N] rustfmt` and that delete, each wherever it stands in a command,
   so behind a wrapper too), a function named like a command cigen trusts (`cat() { xargs sh; }`, `xargs() { sh; }`,
   any program on the allow-list, or `find`, which would feed a `xargs rm`), arithmetic on a value cigen can't see (`[[` with `-eq` and its kin or `-v`,
   `test -v`, `printf -v`: bash evaluates a subscript's command substitution), an integer variable (`declare`, `typeset`
   or `local` with `-i`), a file the step wrote through a redirection, `tee` or `dd of=` and then names in a command
   other than one that runs nothing or a filter (`strict/written.rs`: `echo "sh $S" > gen.sh; sh gen.sh`), and text a
   shell runs with `-c` (after any options and `--`) holding quotes, a backslash, a glob or braces, which can build a
   path cigen doesn't see (`sh -c "sh run_''me.sh"`). Read since #347's B: a backslash in double quotes before a
   character other than `"`, `\`, `$`, a backtick or a newline stands for itself, as in bash, in the grammar and in
   `shell_tokens` alike; a brace group of literal alternatives expands to its words (`strict/lex/brace.rs`), each
   counted as a value cigen can't see (`shell_tokens` keeps the braces) except in a command that runs nothing, as a
   pattern option's value or among `tar`'s files; a quoted glob as the value of `tar`'s, `rsync`'s or `grep`'s
   `--exclude` or `--include` or `find -name` and its kin, and a glob among `tar`'s files that starts with a plain name,
   follows no option and holds no `..` (`strict/patterns.rs`); and a write to `/etc/hosts` or
   `/etc/apt/preferences.d/<name>` with any content, or to `/etc/apt/apt.conf.d/<name>`,
   `/etc/apt/sources.list.d/<name>.list`, `/etc/apt/apt-mirrors.txt` or `/etc/docker/daemon.json` with content cigen
   reads in full (`printf` or `echo` of literal words into a redirection, or piped into `tee` or `sudo tee` with no
   input redirection of its own) and allows key by key and line by line (`strict/system.rs`, `strict/system/keys.rs`).
   Any other write outside the project is refused where it stands, even as a step's last command, since a later step
   may run what it wrote (`SystemSettings`, `targets::outside_write`, `writers.rs` for copies, links, moves and
   extractions). The rule, for review against: an absolute path is read with `.`, `..` and repeated `/` resolved
   (`targets::named`); a write of content cigen didn't see or doesn't allow is accepted outside the project only to a
   device, GitHub's runner files, an allowed system file above, anything but a dotfile in or under `/tmp` or
   `$RUNNER_TEMP` (`/tmp/junit.xml`, `cp x /tmp/artifacts/`, `tar -C /tmp -x`), or a log or report by extension
   (`written::data_file`) directly in the home directory, never a dotfile or a file in a folder of the home directory
   (`~/.bashrc`, `~/.config/**`, `~/.local/bin`, `~/bin`, `~/ws/target`); every other target, one cigen can't name
   included (built from a variable, or a relative path that climbs out of the checkout, `../../../.gitconfig`), is
   refused. A relative target whose `..` climbs above the command's directory (`cp a ../build/app`, `> ../x.log`) is
   kept by `targets::named` and placed by the step walk (#551): `outside_write` records it with the index of the move
   its command pushes (`Carried::climbs`; a piped command's and a compound's are moved to the command that stays,
   `climbs_to`), and `steps/follow.rs` refuses the step when it leaves the project from a place that command runs in.
   A climb in a function, or in nested text (`sh -c`, `$(…)`) whose moves change directory, is refused where it stands.
   A skip is stale only when what a step leaves can differ between runs with the same hash (#564, ruling on #602). A
   download into a file or folder outside the project, or an in-place edit of one, is refused
   (`strict/writers/fetches.rs`, by `outside_write`; `DownloadOutside`, `EditOutside`): `curl -o`/`--output-dir`,
   `wget -O`/`-P`, `gh release download -O`/`-D`, `gh run download -D`, `git clone`, `svn checkout`, `oras pull -o`,
   `sed -i` and `xxd -r`, with `$HOME` or `${HOME}` read as `~`. The runner image's copy of an edited file isn't hashed.
   A path above the workspace root is outside (`paths/above.rs`): from the root climbing above it, or from the
   workspace's parent (`$RUNNER_WORKSPACE`, `${{ runner.workspace }}`, `$(dirname "$GITHUB_WORKSPACE")`).
   `$(realpath ..)` at a target's start is read as `..`. A download into the command's directory is noted as
   `Placed::Download` (a redirect's or `tee`'s target too, `fetched_climbs`), which the step walk counts as outside
   after a `cd` that leaves the project (`follow/placed.rs`, by `Rules::leaves_project`: above the root, the home
   directory or an absolute path that isn't a temporary one) and in a `working-directory` there (`Starts::outside`).
   A program that changes files and runs none (`rm`, `mkdir`, `touch`, `chmod`, `chown` and the like,
   `unmodelled::CHANGES_FILES`) is refused when a path it names holds a value cigen can't see or is a glob outside the
   project (`UnseenTarget`). So is an assignment before a program whose name holds a path part
   (`unmodelled::PLACE_PARTS`: `DIR`, `PATH`, `ROOT`, `PREFIX`, `TARGET`, `DEST`, `HOME`, `BIN` and the like) or whose
   value holds a `/`, from such a value; a search list that adds to itself (`PATH=/usr/local/go/bin:$PATH`) holds what
   it held. Seen values (`unmodelled::SEEN`, matched by whole name) are `$HOME`, `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`,
   `$TMPDIR`, `$CARGO_HOME`, `$PWD`, the workspace, `$(pwd)` and `$(mktemp)` or `$(mktemp -d)`. A literal one does the
   same on every run wherever it leads, `..` or not, so it isn't refused; nor are reads, install prefixes and build
   output, whose content the build makes (`tests/unmodelled_writes.rs`). A variable counts as seen only when the step's
   leading run of plain assignments or `export NAME=value`, before any other command and joined by `;` or newlines,
   gives it a seen value (`T=$RUNNER_TEMP/x.json; rm -f "$T"`) and no other word in the step names it outside an
   expansion (`strict/values.rs`): an assignment in a branch, loop, function, pipe or the background, or after `&&` or
   `||`, and `read T`, `read -aT`, `for T`, `getopts ab T`, `printf -v T`, `export T` or a second `T=`, leave it unseen.
   A variable set to plain text (letters, digits, `_-./:@+,%^` and quoted blanks) by an assignment on its own at the
   step's top level, anywhere in the step, is put in place of each later `$T` or `${T}` before the grammar reads it
   (`strict/literals.rs`, #802): quoted as it stands, unquoted split on blanks (an empty one leaves no word), and
   beside other text only when it holds no blank. Every mention of the name must be such an assignment, and a step
   with a function, `.`, `source`, `eval`, `declare`, `typeset`, `local`, `readonly`, `let`, `IFS` or a variable name
   built from an expansion substitutes nothing. The words a literal went into are also named as files
   (`literal_words`, in `steps/text.rs`), since the files a step names come from its raw words, where
   `./$D/check.sh` names nothing (`tests/working_directory_refused.rs`).
   awk's `>` inside its program is #610; text cigen can't see written into a system file any text may go into
   (`echo "$ip db" | sudo tee -a /etc/hosts`, `system::any_content`) is refused as `UnseenContent`, but for `cat` of
   literal project files with no stdin, pipe or redirection that reads or replaces the input of `cat` or `tee`, none of
   which the job wrote earlier, after only commands whose writes cigen models (`Parser::opaque`, `Carried::opaque`: a
   program that isn't a modelled writer or one that only reads, prints or changes what it names, an action other than
   a plain `actions/checkout`, a CircleCI step other than `checkout` or a module's step sets it, `steps/opaque.rs`;
   a trusted step's is carried, and the later step holds the refusal, `steps/origins.rs`) (`strict/project_text.rs`); the step walk then checks each file is one the hash reads from where
   the command runs (`Placed::Text` in `Carried::climbs`, `Walk::placed_out`, which notes nothing in a walk without
   the checkout, `unplaced`'s), and `Redirect::stdout` lets `cat`'s `2>/dev/null` through. Every other writer into such
   a file is checked too (`strict/system_files.rs`, #602's fifth review): a copy, move or link whose destination (its
   `-t` folder for GNU `cp`, `mv`, `ln` and `install`, or its last operand) is one, or any other program with a word
   naming one (`curl -o/etc/hosts`, `aws s3 cp … /etc/hosts`), is refused as `UnseenContent`, except a `cp` or
   `install` of literal project files under the `cat` terms (`Parser::project_files`), which note `Placed::Text`;
   `tee`, `dd`, `sort`, `uniq` (checked by `written`), shells (their text is read) and programs that only read or
   look at a file pass. The `Placed::Text` note has its own advice (`convert/always_runs.rs`).
   `actions/github-script`'s `script` is JavaScript, read by `steps/github_script.rs` in place of the shell tokens every
   other `with:` value gets (#666). Its names are an allowlist (`github_script/names.rs`,
   #948's review): a small tokenizer reads past strings, comments, template text and regular expressions, and every
   identifier that isn't a member or a key must be a keyword, a name the script declares or one of `GLOBALS`
   (`Object`, `Reflect`, `Proxy`, `Symbol`, `this`, `globalThis` and `fetch` left out). Scopes aren't tracked, so a
   script may not declare one of Node's or the action's globals (`RUNTIME_NAMES`). A computed member or key must be a
   digit. The `UNSAFE` substrings (`require`, `process`, `constructor`, `__`, `fs`, `exec`, `exportVariable`,
   `addPath` and the rest) are a second guard. A small scanner walks its strings, comments and template literals; an expression in code
   (`${{ inputs.code }}` on its own, or inside a template's `${ … }`) is refused, and so is a string, comment or
   template that never closes.
   A script a command runs is checked too (`strict/scripts.rs`, #622): a shell's script operand, through a wrapper or
   not, notes `Placed::Script`, and a relative path run as the command word notes `Placed::Ran`. A quoted command
   word is read when quotes are all that kept it from being literal and it holds a `/` (`Word::only_quoted`,
   `"./tools/x.sh"`, `"./tools/"x.sh`, a composite action's `"$GITHUB_ACTION_PATH/x.sh"`, #665); a quoted keyword,
   builtin or move (`"fi"`, `"cd"`), a backslash inside quotes (how many bash removes depends on the quotes) and
   `$'…'` or `$"…"` are still refused. The step walk places
   either, from every directory the command runs in, only when git's listing says the hash reads it
   (`steps/scripts.rs`): a tracked file, an untracked one git doesn't ignore (known problem 72), or a path through a
   tracked link or a submodule, which the walk follows. What the local disk holds never decides. A path under a
   `node_modules` that an earlier step's install (or a module's) filled is placed too, and the lockfiles of that
   directory and those above it are hashed (`Walk::installed_lockfiles`); an install earlier in the same step doesn't
   count. So is the one file of a same-run artifact from a needed job that uploads one literal path (`Walk::artifact_files`,
   noted by `restored.rs` from `Uploads::files`): it lands under its own name in the download's directory, and that
   job's hash fixes it. An upload of one directory (a literal path ending in `/`) places every path under the directory
   it downloads into (`Walk::artifact_dirs`), unless that's the project's root, where it would place every script.
   Anything else under a download's directory may come from a cache, so it isn't placed. Anything
   else, outside the project or under `~` included, is unplaced. Each reading of a backslash (a character of the name,
   or a Windows separator) must be placed, and a path under the job's checkout directory (`checkout: { path: app }`)
   is read from the project. A function's scripts are placed at
   each call (`Parser::function_scripts`). An absolute path is a program the image holds.
   `oras pull` into the project is a writer too, beside `gh release download` and
   `gh run download` (`writers/downloads.rs`), and both carry the folder they fill (`carried/across.rs`); aria2c
   (`-d`, or `-o` without it), HTTPie and xh (`-o`), axel (`-o`) and copies from cloud storage
   (`strict/writers/buckets.rs`, #634: `aws s3 cp|sync|mv`, `gsutil` and `gcloud storage` `cp|rsync|mv`,
   `rclone copy|copyto|sync|move|moveto|copyurl`, `azcopy copy|sync`, `az storage … download|download-batch`) are
   refused outside the project too; a cloud copy's destinations are its operands after the first remote one (any URL,
   `s3://` for gsutil too; an option of `AWS_VALUES`, `GS_VALUES` or `RCLONE_VALUES` takes the next word, any other
   none, and `az`'s `-fX` is read as `-f X`; `file://` is a local path, its prefix dropped), so an upload or a copy
   between buckets writes nothing, and one into the project is a download whose files its source names; with no operand
   read as remote, every operand counts. Each destination passes `cp`'s outside check (`fetches_outside`,
   `copied_outside`: one that climbs out, such as `$GITHUB_WORKSPACE/../x`, or that cigen can't name, counts). HTTPie's
   and xh's `-o`/`--output` and `wget2` are writes wherever they land (#667's first review). Any other program given a
   URL among its words and either a later word that isn't an option or an option that may name where it writes (a
   short one holding `o`, `O`, `d`, `D` or `P`, clustered or with its value attached; a long one whose name holds
   `out`, `dest`, `dir`, `save`, `download`, `target`, `file` or `path`) is refused as `UnlistedDownload`
   (`strict/writers/unlisted.rs`), unless it only prints or matches text or its writes are modelled (`MODELLED`; for
   `aws`, `az`, `gcloud`, `gh`, `pip`, `go` and `cargo` only the subcommands cigen models, `modelled_subcommand`, so
   `az storage copy -s URL -d ci/x` counts); only the program a command runs counts, not a wrapper's words. The rule
   can't tell a destination from any other later word, so it over-refuses: `kubectl --server=URL get pods`,
   `cosign verify-blob --certificate-identity URL file`, `lychee URL docs`, `npx wait-on URL tools`,
   `gh pr comment URL --body done`; a data file outside the project is a harmless write only directly in the home
   directory (`~/test.log`, `targets::home_data`). Build output to a
   path built from a value (`go build -o "$OUT/x"`, `cargo build --target-dir "$X"`) is refused: neither option is in
   `programs.rs`'s allow-lists, and each takes only a literal path under `$RUNNER_TEMP` (`outputs` in
   `takes_unseen`, `proven::temporary_path`, #616). A download whose target starts with a variable cigen can't name
   (`curl -o "$X"`) is a download outside the project (`fetches::outside`), which `strict_inputs: false` never sets
   aside, unless it's a literal path under `$RUNNER_TEMP`. In a job that runs in a container on GitHub
   (`Job::runs_in_github_container`), `/__w/_temp` is `RUNNER_TEMP` and passes as a temporary directory
   (`Rules::temporary`). A download after a `cd` that leaves the project is outside it (#746): `..` in an absolute
   path is resolved first (`/tmp/../etc`), a `cd` to a variable cigen can't see counts as leaving
   (`Rules::cd_leaves_project`), and past a first `cd` the walk can't follow, each later one is checked from there
   (`Rules::cd_from_unknown_leaves`: `cd /tmp && cd ..` is `/`; a relative path that doesn't climb stays; `popd` or
   `cd -` ends the check), #757. A `cd` to a path built from a variable or an expression (`cd "${X}/bin"`) is refused
   by the strict reader before the walk, so with `strict_inputs: false` a download after it is still set aside.
   A package runner that fetches a package at whatever version the registry has is refused as `PackageDownload` (#715,
   `strict/writers/runners.rs`, from `record_writer`, so a wrapper's words count too): `pnpm dlx`, `pnpx`, `yarn dlx`,
   `uvx`, `uv tool run` and `pipx run` of a package with no exact version (three numbers for node, `==` or `@` for
   Python), the package being the program word or a `--package`, `--from`, `--with` or `--spec` value (a valued
   option's value, such as `--python 3.12` or `--workspace web`, is skipped), and `uv run --with` of one. `npx`,
   `npm exec`/`x`, `bunx` and `bun x` run an installed copy first. Their package with a range or a tag (`eslint@^9`)
   is refused, since npm fetches it when the installed copy doesn't satisfy it. A bare name is noted in order with the
   script's installs (`Carried::packages`, `runners::Node`), and the step walk (`steps/runners.rs`) refuses the step
   unless a `package.json` in a directory the step runs in, or one above it, declares the package, and an install
   (`npm ci`/`install`, `pnpm install`, `yarn`, `bun install`, or the node module's `cd <path> && <install>`) ran
   there earlier: in an earlier step, before the runner in the same script, or at a workspace root above it (#725's
   review, since npm reads `node_modules`, not `package.json`, and fetches the newest release when the package isn't
   installed). An install after a `cd` counts only where the step's one move reaches. The lockfiles of the declaring
   directory and those above it join the job's files. A bin counts for its package through `package-lock.json`,
   Yarn 2's `yarn.lock` and `bun.lock` bin entries, `runners::BINS`, or a declared package named for it whose
   `pnpm-lock.yaml` entry, if any, has `hasBin`. A bin the lockfile lists counts even where `package.json` declares
   nothing itself (a workspace root), and `npm exec --workspace <dir>` looks in that workspace too. Only an install
   from the lockfile counts: none that names a package, `-g`, `--no-package-lock` or `--no-lockfile`. An install
   counts even when it may not run (an `if`, `|| true`, a step's `if:`), since a cache hit that skips it leaves the
   same `node_modules`. `--no`, `--no-install`, `--offline` and `-c` without `--package` fetch nothing.
   A command that names a git hook runner (`pre-commit`, `prek`, `python -m pre_commit`, `lefthook`, by its file name
   and however it's started; `steps/hook_runners.rs`, #544) joins its config to the job's files: pre-commit's
   `.pre-commit-config.yaml` or `.yml`, lefthook's `lefthook` and `lefthook-local` files in each format with or without
   a leading dot, and a `-c`/`--config` file from where the step may be. The project files its hooks run join too: each
   word of a pre-commit `repo: local` hook's `entry` and of every lefthook `run` that names a project file. lefthook's
   `.lefthook/` and `.lefthook-local/` script directories join as patterns. lefthook's `extends:` files join and are
   read in turn, and a glob there joins as a pattern. An `extends:` path outside the project, a `remotes:` entry (or
   older lefthook's single `remote:`) whose `ref` isn't a full commit SHA (a tag, a branch, or none, which follows the
   default branch), a `remotes:` that isn't a list, and a lefthook config
   cigen can't parse make the hash a value used once. A remote pre-commit hook is pinned by its `rev` in the config
   (`tests/hook_runner_configs.rs`).
   A symbolic link's text is placed from the link's directory, or from both readings of a destination that may be a
   directory (`strict/writers/links.rs`); `ln -r` and hard links read theirs from the command's directory. Each placed
   text (`a/b/up/../outdir`) goes to the step walk's "`..` after a symbolic link" check with the step's words
   (`Carried::links`), so a destination or `-t` folder through a link (`a/b/up -> ../..`) is never joined lexically.
   Each link a step makes (`writers/links.rs::made`: the destination, or `-t` folder and name, under both readings) is
   kept as a project path, read from each directory the step may be in, in `Carried::made_links`; a path that goes on
   through one, in that step or a later one, is refused (`steps/through_links.rs`, `pops_a_link`), and so is a link
   text through one an earlier step made. A `cp`, `mv`, `git mv`, `rsync`, `ditto` or hard `ln` is recorded too
   (`Made::Copy`, `writers/copies.rs`, #580, #588), and so is any other write that may make a link
   (`writers/extracts.rs`, `Made::Extract`): where an archive lands (`tar`'s `-C`, `unzip -d`, `ditto -x`, `7z -o`,
   `unar -o`), a clone's or worktree's folder, or `paths::ANYWHERE` for the root, a folder `copies::unquoted` can't
   place, or a writer not on `NO_LINKS` (git forms that write only HEAD's files are listed in `extracts::git`).
   ANYWHERE reaches only later steps, and only project paths: never an absolute path outside the project, `~` or an
   option word, though a short option's attached value is read as a word (`through_links::attached`). A needed
   job's artifact (`across::extracts_artifact`) and a step whose refusals are notes record no extraction. A trusted
   step cigen couldn't read records `Made::Unread` when its words run `ln`, `link` or `cp -s` (`text.rs`, `LINKERS`), or
   `cp`, `mv`, `rsync` or `ditto` (`COPIERS`) while the checkout holds a link (`tree::links_under` of the root) or
   the job made one (#999): the literal folder each destination starts with (`unread_places`, `destination`, which
   reads every spelling of `-t` and `ln`'s one-operand form, and `literal_folder`, which stops at a quote too; a
   destination from the home folder, `text.rs::from_home`, is outside only when literal, with no `..`, on a runner
   `case_platform::linux_only` places, and not holding the project, `Walk::home_holds_project`: CircleCI's
   `working_directory` by `Rules::holds_working_directory` or `in_working_directory`, GitHub's home or `~/work`; another user's home or `~+` is anywhere, #1044), or
   anywhere for none, for one that resolves to the root, or in a step with a `cd`. `cp -s` is read as `ln -s`
   (`copies::symbolic_copy`), and a word that names a link an earlier step made counts as through it
   (`through_links::through_a_link`). The words a copy or extraction records go through `Rules::rooted` first
   (#1044), so a destination spelled from the workspace lands in the project. For a copy: where each source lands becomes a link when the source is one (the job's, or the
   checkout's by `tree::is_link`; a failed question counts), and each link under a source folder, the job's or the
   checkout's (`tree::links_under`, from the index, so sparse-safe), lands under the destination, under both readings of
   a destination that may be a folder. Made links are stored and matched lowercased, as a disk that ignores case reads
   them. A source under a tracked link or a submodule, or one holding a submodule, counts as holding links, since the
   index can't list them by its name (`tests/copied_links.rs`).
   Each name written there is carried into the job's later steps (`strict/carried.rs`, `strict_moves_after`), and so is
   each file the step wrote in the project, a download's output and a copy's destination included (#500,
   `strict/carried/across.rs`). Each folder between a temporary root (`$RUNNER_TEMP`, `/tmp`) and a file written or
   carried is noted as a path from the root (`RUNNER_TEMP/dl`), and a later word naming it, a path under it or the
   root counts as naming what was written, in a step or a local composite action's `run:` (#621,
   `strict/carried/folders.rs`, `tests/written_folders.rs`); both sides are normalised (`//`, `.` parts, ASCII case,
   `/private/tmp` as `/tmp`, `${{ runner.temp }}` and `${{ github.workspace }}` as their variables), a short
   option's or `@` file's value is read from where a root starts in it (`-I/tmp/dl`), and a `..` under a root with a
   noted folder counts. Every write into the project (`folders::written_folders`: a redirection, `dd of=`, a download,
   and a copy's destination folder, its `-t` value or last path, not its sources) notes every run of names ending at
   the file's folder (`tools/dl`, `dl`); one whose content cigen can't see (`unseen::unseen_source`: a program that
   reads the network, another machine, a container or another git ref, from a named list (`NETWORK`: gh, cloud CLIs,
   kubectl, ssh, nc, httpie and the like; `git` by `carried/git_reads.rs`, #635's sixth and seventh reviews: a
   subcommand that reads a server or other refs (`fetch`, `pull`, `clone`, `ls-remote`, `lfs`, `remote`,
   `for-each-ref`, `branch`, `tag`, `stash` and the like), a ref sweep (`--all`, `--branches`, `--remotes`, `--tags`,
   `--glob`, `archive --remote=`), or a revision other than `HEAD` or `@` (with `:path` or `^{…}`, never `~N` or
   `^N`), a hex SHA or the index (`:path`), alone or in a range; the reader has no checkout to tell a tracked path
   from a revision, so a bare word before `--` counts as one (`git diff src/a.rs > x` counts the root: an
   over-refusal, never a false skip), while a word after `--`, an option's value and the words of `status`,
   `ls-files` and the like are paths;
   `docker` or `podman` `run` and `exec`), `tee`, a URL, scp's or rsync's `host:path`, a path outside the project, a
   word holding a variable other than `$GITHUB_WORKSPACE` or `$PWD`, an expression or a command's output
   (`echo "$SCRIPT" > x`), a redirect fed by a pipe whose text cigen didn't see (`Parser::after_bar`; #635's fifth
   review), or any writer other than a copy)
   notes the project's root and every run of names between it and the file (`tools`) too,
   so a copy of a project file or a redirect of a command's output (`cp .env.example .env`, `cargo test > test.log`)
   leaves `npx eslint .` skipping (#635's fourth review). A copy of a file git doesn't track
   (`cp .secrets.local x`) still counts as seen: that's #634's. A later word ending in a noted folder, a short option's
   value after any letter (`-Idl`, `-Ddl`), or naming a noted root however it's spelled (`.`, `./.`, `.//`,
   `$GITHUB_WORKSPACE`), counts (#635's second to fourth reviews). A script given no arguments that reaches a
   download from its working directory isn't seen, and an expression in a local action that mentions a root counts
   even where it only prints. The runner's literal paths are read as the roots (`/home/runner/work/_temp`,
   `/Users/runner/work/_temp`, `/__w/_temp`; `…/work/<r>/<r>` as the workspace). In a local composite action's
   `run:`, any expression mentioning `runner` and `temp`, or `workspace`, other than the bare forms, counts as naming
   a root (`folders::names_a_root`), and the step's `with:` values are matched as its `run:` text is
   (`steps/actions.rs`). A tracked project folder a step gives a project script it runs (`tools/check.sh tools`, `sh
   tools/check.sh tools`) makes every file under it an input (`strict::script_arguments`, `Walk::folders_given`,
   `tests/folder_given_to_script.rs`, #664). Only plain words count; a folder a script reaches some other way (a
   variable, a default inside the script) is still the script's to name.
   A writer whose files cigen can't list (a download named by its URL, a git work-tree
   command, an extraction, a directory copy, a name it can't see or a token, a copy found
   inside another command) carries `Carried::unnamed`, after which a later step may run nothing
   (`Why::AfterUnnamedStep`); a local composite action whose `run:` steps name a carried file, or any after an unnamed
   write, makes the job unhashable (`steps/actions.rs`; `tests/written_across_steps*.rs`). A download, checkout or
   install whose files its source names (`strict/writers/downloads.rs`: `gh release|run download`, `gh repo|gist clone`,
   `gh pr checkout`, `gh repo fork --clone`, `pip download`, `pip install -t`, aria2c, axel, httpie `--download`,
   a cloud copy into the project (`writers/buckets.rs`), `curl -K`,
   svn, hg, `cargo vendor|install --root`, `go get|mod vendor|work vendor`, `apt-get download`,
   `cmake --install --prefix`, `make install DESTDIR=`), an artifact no needed job uploads (`steps/restored.rs`:
   `run-id`, `repository`, `github-token`, `pattern`, no `name`, a name no `actions/upload-artifact` of a job it needs,
   directly or not, uploads, compared as literal names: `matrix.<key>` put in from each combination GitHub runs (lists,
   less `exclude`, `include` added as GitHub does, a missing key empty),
   `github.sha`/`run_id`/`run_number`/`run_attempt` as text, any other expression unknown, matrix keys matched without
   case (two spellings of one key, at the top or in an entry, unknown) and values compared loosely as GitHub's `==`,
   `steps/artifacts/names.rs`; or a name a job outside the needed ones may also upload, case ignored, or with a name it
   can't expand (an `include`, an `exclude` or a value that isn't a string in the matrix its name uses), by
   upload-artifact in any case, its sub-actions, upload-pages-artifact, the upload steps of a local composite action
   (read from the project by the hash's walk, `steps/artifacts/local.rs`, a path under the job's checkout `path` read
   from the project's root; the config-only walk that decides placement leaves local actions to it), any other local
   action or an unknown sub-action, whatever its inputs, or a name using a key some combination lacks (a name with no
   matrix value is that one name in every instance, a cigen `matrix:` job's included, `tests/artifact_names_cigen_matrix.rs`),
   `steps/artifacts.rs`, `steps/artifacts/outside.rs`, `tests/artifact_outside.rs`, `tests/artifact_names.rs`,
   `tests/artifact_immutable.rs` (a remote action that uploads by itself, or github-script calling `@actions/artifact`,
   isn't seen); an upload that can't replace an artifact (`steps/artifacts/immutable.rs`: upload-artifact v4 or later by
   tag or by a release commit listed up to v7.0.2, 11 Dec 2026, with a note from `validate` and `generate` for an
   unlisted commit, `upload_artifact_unlisted_release`; `overwrite` absent or literally false) counts only against a name no needed upload
   certainly makes (v4 or later, no `if:` or `continue-on-error`, `if-no-files-found: error`), or for a downloader whose
   `if` calls `always()`, `failure()` or `cancelled()` (#579's rule reversed for those uploads, VisualCI's CI); a
   third-party downloader; the download step is then a writer, blamed for the later steps it refuses and able to take
   `trust_inputs`, `tests/trust_inputs_artifact_blame.rs`)
   and a build tool reading
   a carried build file
   (`carried::across::reads_carried`) count too
   (#512,
   `tests/uncounted_writes.rs`); a cache restore is taken as given (inputs.md). When the needed upload's `path:` is one
   archive file, it lands as that file name in the download's directory (`Carried::artifacts`), and a `tar` or `unzip`
   from the root, before any change of directory (in a nested shell too), that reads only such archives no other
   command named first (`Parser::taint_artifacts`) stays named
   (`carried::across::extracts_artifact`; every `-f`/`--file`, a cluster that takes another value first refuses, unzip's
   `-d`/`-P` values skipped: `carried/archives.rs`; `tests/artifact_extraction.rs`, which also checks a change to the
   needed job's input runs the dependent).
   Outside the project, a copy's or extraction's every argument name is carried (the directory's, the sources'; a
   directory inside an option word too, `--target-directory=/tmp/d`, `-rt/tmp/d`, `-C/tmp/u`), matched as whole path
   components: a command there that names one other than to read or print it (`sh /tmp/x.log`, `cd /tmp && sh x`,
   `apt-get -c /tmp/x.log`, `APT_CONFIG=/tmp/x.log apt-get`), or a line naming
   one written to `$GITHUB_ENV` or `$GITHUB_PATH`, is refused (`RunsWritten`). Of a copy's or extraction's options,
   only those cigen knows name a path count as one, read from after their letter (`-C./build` is `./build`), and
   any other option's value is skipped, joined or the next word (`--exclude=/node_modules`, `--suffix=/x`, bsdtar's
   `-s /old/new/`; a long option abbreviated, such as `--t=`, counts for the path options only, and skips no next
   word), for tar, bsdtar, cp, mv, ln, install, rsync and unzip (`carried/targets.rs`). Other programs keep
   the wider reading (`carried::path_text`): a short option's text from its first `/`, `~` or `$`. A step word that
   reaches a symbolic link in the checkout leading out of it (`tools/x.log -> /etc/apt/apt.conf.d/99x`, or a directory
   link on the way) makes the job always run (`steps/links_out.rs`, `link_out_of`). An extraction that keeps its
   members' absolute or `..` paths (tar's and bsdtar's `-P`, `--absolute-names`, `--insecure`, unzip's `-:`, 7-Zip's
   `-spf`) writes wherever they say, so it's refused wherever it points (`writers/options/members.rs`). A cluster is
   read up to its first letter that takes a value, which differs by tar: GNU tar's `-s` takes none (`gtar -xsPf` keeps
   `-P`), bsdtar's takes a pattern, and plain `tar` stops only at letters that take one in both. Other extractors aren't
   checked (known problem 59). A script run from a temporary directory as the command, or as the first word after a
   shell or interpreter's options (`sh /tmp/d/x`, `python3 $RUNNER_TEMP/x.py`, `bash --rcfile=/tmp/r`), is refused in
   any step (`RunsTemporary`, `carried::runs_temporary`), but for one under a literal directory of its own in `/tmp`
   that `actions/download-artifact` filled with an artifact a needed job uploads (`Carried::fetched`,
   `restored::fetched_dir`, #605): the needed job's hash is in this one's. Only on a job whose every run is on a
   GitHub-hosted runner (`schema::hosted`, `Job::github_hosted`): a self-hosted or larger runner, a group or an
   expression may hold an earlier job's file there that an artifact without one leaves in place. Such a download restores nothing for
   `NamesRestored`; any other action after it forgets the directory, any other download into it is a write cigen can't
   name, and a script path with `..`, an expansion or a glob after the directory isn't one under it
   (`tests/artifact_outside_project.rs`). `$RUNNER_TEMP` isn't one, since a script path built from a variable is
   refused anyway. After an `actions/cache`, `actions/cache/restore` or
   `actions/download-artifact` step whose `path:` is in a temporary directory, any later word naming a path under it is
   refused, however it's spelled (`nohup /tmp/d/x`, `bash -o pipefail /tmp/d/x`, `sh //tmp/d/x`, `sh /var/../tmp/d/x`,
   `$RUNNER_TEMP`'s real path on each hosted runner, `/home/runner/work/_temp`, `/Users/runner/work/_temp`, a container
   job's `/__w/_temp` and Windows' `D:\a\_temp` or `D:/a/_temp` on any drive (`C:` on larger runners), whose backslashes and drive letter are evened out,
   #916, `tests/runner_temp_spellings.rs`; `NamesRestored`, `steps/restored.rs`, `strict/restored.rs`):
   what's there came from project files cigen can't name. A `path:` relative to the workspace, or from
   `${{ github.workspace }}`, is read from a hosted runner's workspace (`/home/runner/work/<repo>/<repo>`), so
   `../../_temp/d` is `$RUNNER_TEMP/d` (`restored::from_workspace`, #474). After such a restore, a word with a `..`
   cigen can't resolve is refused as well, since cigen can't tell where it lands (`restored::climbs`;
   `tests/restored_relative_temp.rs`): one that climbs above its step's directory (`cat ../../_temp/d/x`), or one
   that pops a variable, an expression or `~` (`$PWD/../x`). Those last are refused for the variable first today, so
   `climbs` backs that refusal up. Restores elsewhere are known problem 58. A carried directory
   name refuses a later write into it too (after `cp coverage.xml /tmp/artifacts/`,
   `pytest --junitxml=/tmp/artifacts/junit.xml`; after `cp x /tmp/`, any later word under `/tmp`): cigen can't tell a
   program's output option from one it reads. A build tool after such a write in an earlier step is
   not refused, so a committed build file that includes a temporary file an earlier step wrote isn't seen
   (`tests/strict_review410_outside.rs`). A path word holding a backslash
   is hashed both as bash reads it (a character of the name) and as Windows does (a separator), and a whole shell word
   is a name too, so a quoted name with a space is hashed (`paths::readings`, `steps/text.rs`). Each refusal is a `Why`
   (`strict/why.rs`), and the refusal's error gives its hint, a spelling the grammar reads (`strict/hints.rs`):
   `strict/tests/hints.rs` checks a
   refused line and the hint's example for every reason, and `tests/strict_hints_hashed.rs` that each file a hint names
   is hashed. The raw-text check (move words even split by quotes, `$'…'` outside quotes (`guard/ansi.rs`, #1095: any
   `$'` counts in text with a `#`, `<<`, backslash, backtick or `$(`), `/dev/stdin`, the directory options of `env`,
   `make`, `git`, `pnpm`, `docker` and `podman`) is an extra refusal only: it never places a step. PowerShell and cmd
   scripts are placed only as one plain literal command; a `shell:` cigen
   doesn't read, and `BASH_ENV`, `ENV` or a directory variable in a job's, block's or step's `env:`, are unplaced. The
   steps a module adds aren't walked (`Job::module_steps`): their text is cigen's own, and
   `src/modules/plain_parameters.rs` fails if any module parameter set to shell syntax loads and reaches a step (every
   module checks them with `shell::check_token` today). Other strings in a step (`with:`, `env:`) always are. A job with
   a directory cigen can't place (a variable, expression or template, alone or after the workspace, including a CircleCI
   run step's `working_directory`, a glob, a `..` after a component that is a symbolic link on disk, a path that leaves
   the project, an absolute, home or temporary path, over 64 directory changes in a step, over 16 places, `pushd -n`, a
   `popd` or `cd -` with nowhere to go back to, a backslash on a runner cigen can't tell is Windows or not), or a step
   the grammar refuses, is a refusal, decided from the config alone. Each refusal has an origin
   (`inputs::trust::Origin`): the step of the job or of a command it came from, or one of the job's own keys (a
   variable an `env:` sets for the whole job, `defaults.run.working-directory` or `defaults.run.shell`), and the job's
   policy (`trust::Policy`) decides what it does (`trust::Handling`). Under `strict_inputs` (a boolean at the top
   level, per workflow beside `skip`, and per job; the most specific wins; default `true`), a refusal with no
   `trust_inputs` is an error in `generate` and `validate` (`refused_step`, `inputs/trust/report.rs`), located at the
   step's key path (`commands.<name>.steps.<i>` for a command's step, named "of command `x` (in job `y`)"; a step inside
   a CircleCI `when:` or `unless:` has its own origin, `….steps.<i>.when.steps.<j>` (`trust::branch_origin`, read by
   `steps/ordered.rs` `branch`, #768), so a `trust_inputs` beside its `run:` or `uses:` covers it alone; the config
   check takes it there (`config/trust_inputs.rs` `branch_error`) and `orchestrator/convert/steps.rs` takes it off
   before the provider, `tests/trust_inputs_when.rs`), whose help
   gives the line to paste, `strict_inputs: false`, the advice that a step fetching code or data at its latest version
   has no honest reason and its job should be `always_run: true`, and the grammar's hint for each reason
   (`orchestrator/convert/always_runs.rs`, `trust::report::advice`); the job always runs
   (`AlwaysRuns::UnplacedDirectory`) and never skips on a refusal. A job that runs every time anyway (no `inputs`,
   `always_run`, the `cigen_install` job, a reusable-workflow caller) gets no error for a refused step
   (`report::runs_every_time`): `generate` warns that it always runs, naming the step, and a job that needs it names
   that need, the step and where it is, in `generate`'s note, `validate`'s `job_never_skips` and `cigen plan`
   (`orchestrator::need_why`, the protocol's `JobDefinition.refused`, `planning::reason_text`; #614 fixed). With
   `strict_inputs: false` the refusal is set aside: a warning (`step_set_aside`; `validate --strict` ignores it) and the
   job hashes its inputs and what cigen detects, so it can skip, unless cigen knows the step runs a file it never saw:
   one the job wrote, a path through a link it made, a temporary directory's script, what a pipe hands a program, a
   local action running a written file (`paths::runs_unseen`, `Policy::handling_of`, `Handling::Unseen`), or #564's
   download to or edit of a file outside the project (`leaves_outside`, `tests/unmodelled_writes_rerun.rs`; a download
   sent there by `>`, `tee` or `dd`, or by `-o` to a path that climbs out, `Placed::Fetched`, is one too:
   `writers/fetches/stdout.rs`, `tests/trust_inputs_lenient_rerun.rs`): that job
   runs every time, and `job_never_skips` and `explain` name the file (`tests/trust_inputs_unseen.rs`, with a mockci run that
   a changed link target or copied script still runs the job). `cigen plan` gives such a job itself the step and the refusal too
   (`planning::REFUSED_STEP`, from `JobDefinition.refused`), never "a job it needs always runs", and so does
   `validate`'s planner warning. `validate` says why once: it sets `report::list_never_skips`, and converting then
   leaves out its own note for a job `job_never_skips` lists (a reason not by design, and no `always_run`;
   `tests/strict_reason_messages.rs`). `command.rs` checks a script run by a name the job wrote
   (`sh gen.sh`, `./gen.sh`: `carried::runs_written_script`) or from a temporary directory before a program's other
   refusals, and reading on past a refusal gives such a run, or a download or edit outside the project
   (`why::never_aside`), as the step's reason (`read_on`, and `read_lines` for a step read line by line after a
   here-doc), so that's the reason given; a write to a settings file (`/etc/apt/apt.conf.d/x`) is carried though
   refused, so a later `apt-get -c` on it is such a run. `trust_inputs: "<reason>"` beside a `run:` or `uses:` step's own keys trusts that step, in the job or
   in a command; a job-level `trust_inputs:` mapping from `env.<NAME>`, `defaults.run.working-directory` or
   `defaults.run.shell` to a reason trusts that key only, never a step. `config/trust_inputs.rs` refuses
   (`invalid_value`) one on a step that calls a command, a cache step or a `- modules:` step (`schema/step_parse.rs`),
   inside `run:`'s mapping or anywhere inside a step (`with:`, `env:`, a call's parameters), a misspelt key
   (`trust_input:`), an empty or non-text reason, and a job key outside that list; `vouch:`, which it replaced, is an
   `unknown_key` suggesting `trust_inputs` wherever a key can be (a step, a nested step, a job, a workflow, the top
   level: `config::suggest`), but not inside a mapping such as `with:`, where it's the action's input. The providers
   never see it. A `trust_inputs` that covers no refusal (a step cigen reads, a key it doesn't refuse or the job doesn't
   set) is a warning (`trust_inputs_unneeded`). Trusting works like an `unsafe` block: the refusal is a note, and the
   step, and what it leaves behind that cigen can't follow, is taken as covered by the job's inputs and what cigen
   detects: a write it can't name, an environment file, git hooks (`steps/origins.rs` restores those flags to what was
   carried before it), so nothing after it needs a trust for them. What cigen follows is carried as from any step: files
   written by name, links made, directories restored, so a later step that runs a named download or a path through a
   link the trusted step made is refused on its own (`tests/trust_inputs_followed.rs`). A refusal doesn't stop that: the
   parser carries what it read before the refused command and reads on from the next command for the rest
   (`strict/read_on.rs`; a line it can't split into tokens, such as a here-doc or `<<<`, is cut at its `;`, `&&`, `||`,
   `|` and `&` outside
   quotes and substitutions and read a piece at a time, and a piece that won't lex is read for its substitutions'
   commands), throwing away the moves it reads there, so the step stays
   refused and only what it leaves grows. Each refused command is also read alone, from a clean state, for its own
   writes and links (`strict/alone.rs`): a writer refused for what came before it in the step still writes. Validate's
   `refused_step` help and `explain`'s trusted section carry the list of what a trusted step leaves unfollowed
   (`trust::report::UNFOLLOWED`). A trusted or set-aside step is hashed as `vouch:` was (`steps/trusted.rs`): the step's
   whole definition and reason are part of the job's definition, the files it names are looked up from where it starts,
   it's taken not to change directory, a word starting `$PWD/`, `${PWD}/`, `$(pwd)/` or `` `pwd`/ `` is read from there,
   each word that is a glob of project paths (`tools/*.sh`) is added to the job's patterns like a `compgen -G` glob, and
   each that names a tracked directory adds `<dir>/**` (`**` for `.` at the root). `.` is read only from where the
   step starts, never from the root a step's own `working-directory` replaced (#692;
   `tests/trust_inputs_working_directory.rs`), unless the step's text may move its shell (`trusted::may_move`: a word
   `cd`, `pushd`, `popd`, `eval` or `source`, or a `.` command): `lenient_moves` never follows an unread step's moves,
   so `.` is then every directory it may be in, as for its other words. A step that sources a script or runs `eval`
   adds `**` (`trusted::sources`): only a command's own word counts, read from its text cut into commands with its
   quoting read (`trusted/sources/split.rs`, #925), so a `.` another command is given (`docker build -t "a:${H}" .`)
   is an argument, and each `$( )` or backtick substitution, inside double quotes or `${A:-…}` too, is read as
   commands of its own; text whose quoting doesn't balance is cut at every separator and any word of a piece that
   leaves a quote open counts (`tests/trusted_dot_argument.rs`). A step whose sourced scripts cigen reads in full
   (#904) never gets there: `text/sourced.rs` takes each `source PATH` line out before the step is read, and the script
   is an input, when each line is alone, before any command but `set`, PATH a held, unlinked project file with a `/`,
   the step has no `eval`, no earlier step may have written it (`Carried`'s unseen flags or
   its name), and every line of it is a comment or `export NAME=literal` (`trusted/sources/literal.rs`: no `$`,
   backtick, `\`, `/`, `~`, glob or flag in the value, no `.` or `..` piece, no value naming a project file, no name in
   `variable_changes_commands` or starting `LD_`, `DOCKER_`, `BUILDKIT`, `COMPOSE_`, `GIT_` or `BASH`;
   `tests/sourced_literals.rs`, `tests/sourced_docker_build.rs`). Any other script sourced in that form, from one
   directory, is read in place: its committed text stands for its line and the strict reader judges it as the step's
   own, so a `cd` there moves the commands after it, when it holds no `return` (which stops a sourced script partway,
   where text in place would go on), no `source`, `.` or `eval` of its own, no carriage return, and text that ends at the top level
   (`strict::complete`: no final `\`, open quote, here-doc or unclosed compound command, which would run on into the
   step where bash ends the sourced file), in a step
   that isn't trusted or set aside, whose text is read less closely than hashing every file (#604,
   `Walk::inlined`, `tests/sourced_scripts.rs`). The issue's virtualenv script stays refused for its
   `export PATH="…:$PATH"` (known problem 52). A refusal that appears only when the
   job hashes (a symbolic link, a local action cigen can't place, both read from the project's files: `inputs::refusals`
   with a root) makes the hash a value used once under `strict_inputs`. A refusal no step or key can hold (in a parallel
   group, a command parameter's default) has `Fix::Nothing`: only `strict_inputs: false` or a rewrite. Steps are read in
   the order they run (`steps/ordered.rs`): a command's steps where the job calls it, inside a CircleCI `when:` or
   `unless:` too (#855, `tests/when_command_order.rs`), so a command used last is read last; one named elsewhere than as
   a step (in a parameter's value) is read both before and after every step. A step refused only for what an earlier step left (a write cigen can't name, a named file that writes
   `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`, git hooks it may have installed) is blamed on every earlier step that
   left it, in one pass, each an error saying "cigen can't follow what it leaves for later steps" that quotes the write
   cigen couldn't name and names the later step (`steps/origins.rs`, #595 fixed). For an environment file it names the
   files the search went through and why the last counts: it names one, cigen can't read it, it isn't text, or it runs
   a script by a path cigen can't see (`env_files::Scan::trail`, `Left::env_file_trail`, #658). Each step's own leftovers are recorded
   apart (`Carried::left`), so a second writer is named too. When every writer it would
   name is trusted and the step is still refused, what refused it came from no recorded writer, so the step holds its
   own error too (`Walk::blamed`, #626). A local action whose steps run git after a hooks install is
   refused in the grammar's words (`strict::after_hooks`), so it's blamed on the installer too. A trusted writer's
   leftovers aren't carried, but each later script is also read as if they were (`steps/probe.rs`): a refusal that
   reading gives covers the trusted writer, so the trust the error asked for never gets `trust_inputs_unneeded`, while
   one no later step needed still does. A matrix job's steps take their origin from the step as written
   (`trust::written_steps`), so a step whose text differs per entry is one error, and one `trust_inputs` covers every
   entry. `generate`'s always-runs warning and runs-every-time note print once per process (`report::once`), not once
   per pass over the config. A `matrix:` job is judged instance by instance, each with its entry's values in its steps,
   as generating it does (`inputs::unplaced_instances` through `orchestrator::job_instances`, which `JobDAG::build`
   uses): `generate` and `validate` refuse the step when any instance can't be placed (and, set aside or in a job that
   sets `always_run`, `job_never_skips` names those instances when the others can skip), and replay asks each instance
   alone (`SkipFlows::of_instance`), so the generated workflow, `explain` and replay agree (#407,
   `tests/matrix_written_dirs.rs`). `cigen generate` prints `note: job <id> runs every time: <reason>` for each job that
   runs every time by design (no `inputs`, `always_run`, a need that always runs, checkout options, a reusable-workflow
   caller, a CircleCI Windows executor), so none does so silently. `explain` lists trusted, set-aside and refused steps
   with a `refused:` line for each reason (`commands/explain/refusals.rs`, JSON `derived.refusals`), and replay counts
   trusted and set-aside steps (`trusted`, `totals.trusted_steps`, `trusted_jobs`; `replay/trusted.rs`). Tested in
   `tests/trust_inputs.rs`, `tests/trust_inputs_hashing.rs`, `tests/trust_inputs_order.rs`,
   `tests/trust_inputs_skip.rs`, `tests/trust_inputs_steps.rs`, `tests/trust_inputs_writers.rs`,
   `tests/after_refusals.rs`, `tests/command_modules_refusals.rs`, `tests/working_directory_refused.rs` and the
   `trusted_steps` golden fixture. A trusted or set-aside step can still run or read a project file it doesn't name, or
   set up a later step to (a system file, `PATH` through `$GITHUB_ENV`): the trust is the config's word for that. A
   program that writes `$GITHUB_ENV` or `$BASH_ENV` itself with no `$` in its text isn't seen (`python -c` reading
   `os.environ`), nor a script a literal path names that runs another by a variable. A CircleCI template where a value
   may stand (`echo`, `test`, an assignment) is pasted in as text, so a pipeline value holding shell syntax
   (`; sh tools/x.sh`) can run a script cigen doesn't hash; the value itself is hashed. A `cd` in a script the step runs
   isn't seen, nor a command that runs in another directory through its own option (`sudo -D`,
   `Start-Process -WorkingDirectory`), nor inline interpreter code that builds a script's path
   (`python3 -c "os.system('sh tools/' + 'x.sh')"`, `node -e`, `perl -e`), nor a file one step writes and a later step
   runs (a configuration file one step writes for a later step's program included), nor a variable cigen doesn't list
   that names a script without a script's extension (`TOOL=tools/check`), nor a source file the step writes and then
   builds, nor a `PATH` directory that's a symbolic link into the checkout or a self-hosted runner's work directory
   under a name other than `_work`, and a `cd` through a symbolic link is followed by name, not to where the link points
   (a `..` after one is unplaced, but a link the job creates itself isn't seen). Image tags (`rust:latest`) resolve to
   the digest their registry gives when the job hashes (`src/hashing/floating/image.rs`), with these limits: the job
   pulls its image before its hash step asks, so a tag that moves in between records a pass for the old image under the
   new digest (pinning by digest closes it; the planner pinning the job's image to the digest it planned is the fix, in
   DIRECTION.md); a private image is looked up with the job's login read from the hash step's environment, or
   Docker's own (`image/login.rs`, #952, `tests/image_registry_logins.rs`); a GitHub expression the step can't read
   itself (`${{ secrets.X }}`) goes in the hash step's `env`, and the planner's, as `CIGEN_LOGIN_<hex>`
   (`login_variable`, the provider's `logins.rs`, #956, `tests/github_login_secrets.rs`); a pin by digest,
   with or without a tag (`app:1.4@sha256:…`), is exact: its text is hashed and no registry is asked, since Docker
   pulls the digest whatever the tag says (a tag republished upstream once failed every hash step until a Dockerfile
   changed; `tests/image_registry_logins.rs`, `tests/build_image_digests.rs`); an image from an expression
   other than `${{ matrix.<key> }}` or a pipeline value the hash step was given runs every time; hosted runner images
   (`ubuntu-latest`) aren't resolved, nor is the `cimg/base` tag (`SETUP_IMAGE`) a CircleCI job runs in when it leaves
   `image` at its default; replay can't know a tag's past digests, so a job with one counts as running on every commit
   unless `--assume-fixed-images`. A Rust toolchain a step installs itself (`dtolnay/rust-toolchain@stable`, `rustup` in
   a `run:`, `cargo +${{ matrix.rust }}` with GitHub's own matrix) hashes as words; only the `rust` module's channel is
   resolved (known problem 31). Toolchain pins and lockfiles go into every job, so a `yarn.lock` change reruns Rust
   jobs.
2. GitHub Actions skipping with `skip: in_job` (the default) happens per step inside a started job, so a skipped job
   still gets a runner and a checkout. `skip: planner` avoids that, but a job that runs GitHub's own matrix from an
   expression, with `continue-on-error` or with a runner that reads `matrix` always runs under the planner (each entry
   checks its own pass in the job), and the planner costs a runner on the critical path. When the plan runs a matrix
   job it planned, its entries that passed before still start, then skip their steps.
3. Markers in the GitHub Actions cache inherit its limits: scoped by branch (a pull request's pass is invisible to
   `main`), evicted after 7 days unused or sooner once the repository's cache passes its size limit (10 GB by default;
   oldest first), one lookup per job. `cigen replay` models the 7 days but not the limit.
4. Templating was removed in the October 2025 plugin rewrite, so `{{ ... }}` in commands passes through literally (see
   the `set_env` command in the `circleci_rails` fixture output).
5. Resolved (PR #9): the JSON schemas in `schemas/v1/` are generated from the schema types.
6. Resolved (PR #23): cigen finds its providers in `CIGEN_PLUGIN_DIR`, beside its own executable, or in
   `/usr/local/lib/cigen/plugins`, never in a compile-time path.
7. Resolved (PR #7, #11): both providers are split into modules under 300 lines.
8. Resolved (PR #19, #22): the README and the docs site described old keys and features that don't exist.
9. Resolved (PR #25): generated workflows had no way to install cigen outside cigen's own CI, where a job named
   `build_cigen` was special by name. They now install the release that generated them (`cigen_install`).
10. Local `act` runs: the CI runner image (`scripts/build-ci-runner.sh`) installs the cigen release its Dockerfile's
    `CIGEN_VERSION` names with `install.sh`, which `tests/ci_runner_version.rs` holds to `Cargo.toml`'s version (#576),
    so a release can't leave it behind. With act's default image, jobs in a `rust:latest` container can't run JavaScript
    actions (no Node), so the artifact download fails. On GitHub this works, because the runner provides Node to
    container jobs. Used as act's `ubuntu-latest`, the image runs as its `runner`
    user, which can't write act's root-owned copy of the workspace, so `cigen_plan`'s artifact download fails too.
11. Resolved (PR #12): steps kept only the keys cigen models, so `uses:` steps and `run:` strings lost their `name:`,
    and keys such as `if:`, `id:` and `shell:` were dropped (and left out of the job hash).
12. Resolved (PR #15): the GitHub provider dropped steps that use a command and ignored `services` and the top-level
    `github:` block.
13. Resolved (PR #73): CircleCI skipping couldn't run end to end. The setup job ran `cigen generate main`, which the
    CLI rejects, and passed the skip list in `CIGEN_SKIP_JOBS_FILE`, which nothing read, on an image without `cigen`.
14. Resolved (PR #21): generated hash steps ran `cigen hash --config .cigen`, which failed in a `cigen.yml` project.
15. Resolved (PR #21): the generated GitHub workflow header named `.cigen/workflows/` and a `cargo run` command
    whatever the layout.
16. Resolved (PR #88): `matrix` expanded a job into one job per combination, named `<job>-<values>`, but the values
    never reached the job's steps or modules, and `cigen hash` didn't know the instances (`test-stable`), so every
    instance ran on every commit. Each instance now gets its entry's values wherever the job says
    `${{ matrix.<key> }}` and passes its entry to `cigen hash --matrix`, which hashes the job as that instance runs it,
    so changing one entry reruns only that instance (#47). (Job names were fixed in PR #31: characters neither GitHub
    nor CircleCI allows become `_`, so `1.90` gives `test-1_90` instead of a name both rejected, and collisions are
    errors.)
17. A job's `artifacts:` (sent as `JobDefinition.artifacts`, its paths, which are in the job's hash) is handed on
    and restored on CircleCI (unreleased, on main; `plugins/provider-circleci/src/outputs.rs`). A planned job
    that records itself, in a Docker image on CircleCI's cloud (no `resource_class` with a `/`), with no pass store,
    packs its outputs after its own steps and before the gate's marker, so a failed check leaves `cigen_gate` red. It
    uses the shared scripts and persists the tar to the workspace (root `/tmp/cigen/workspace`) on every pipeline. It saves the tar as `cigen-outputs-v1-<job>-{{ checksum hash }}-branch:{{
    .Branch }}:{{ epoch }}` after `Mark pass`, which halts a fork build, a tag pipeline and a toolchain mismatch, and
    before the marker. A job that needs it (not over `after`), in a Docker image on the cloud, clears any old tar,
    attaches the workspace and unpacks and checks the outputs after its checkout. The attach brings every upstream
    layer of the workspace, the user's own and the gate's markers too. A POSIX step first checks the image has bash and
    GNU tar and names the fix when it doesn't; the scripts name `shell: /bin/bash`, and `tests/posix_steps.rs` checks
    every other CircleCI step. The job also gets a `restore_cache` of the entry, this branch's and then the default
    branch's, with `unplanned` in its keys in place of the checksum, so it matches nothing until the plan fills it. The
    setup job passes `--restores <job>=<producer>` for each such edge, and the producer may skip on its pass while the
    job runs. The plan then writes the checksum (base64 SHA-256 of the producer's hash file, as CircleCI's `checksum`
    reads it) into the keys, sets the unpack's `CIGEN_SKIPPED` and `CIGEN_HASH`, and drops the attach when every
    producer the job takes outputs from skipped (`src/commands/plan_circleci/restores.rs`, shared names in
    `src/outputs/circleci.rs`). It drops each unfilled restore when it rewrites the config. A skipped producer with no
    hash, or a job with no restore or unpack step for it, fails the plan, so every job runs. An evicted entry fails the
    unpack with the fix (`skip_cache`, or a commit flag whose effect is rerun). An evicted marker runs the producer.
    Only direct needs take outputs, so a job further down never gets a `--restores` edge for it, and nor does an
    approval job, which runs no steps. A job on a self-hosted runner, a machine, macOS or Windows
    executor neither hands on nor receives outputs, nor does a producer with `parallelism` or a job that reaches a
    producer through an approval job. `cigen generate` warns about each (`CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB`,
    `outputs_warnings.rs`), and the setup job passes no `--restores` for those edges. On GitHub
    it works only for a planned job that saves its own record
    (`Planning::saves_own_record`, `plugins/provider-github/src/planner/restore.rs`: on a Linux runner, not in a
    container, recordable by the gate with no condition on other jobs, and never beside a `pass_store`, which
    `build_jobs_mapping` refuses too): it packs the files under its outputs that git doesn't track (`git ls-files
--others`, so a tracked file comes from each job's own checkout) into a tar, refusing a symlink anywhere in an
    output, and failing when tar does, uploads it as
    the run artifact `cigen-outputs-<job>` on every trigger, and saves it as its pass record (one cache entry,
    `<pass key>/<run id>-<attempt>`, looked up by the prefix `<pass key>/`; the gate records it no more). A job that
    needs it, not in a container and with no `if` that decides for itself, unpacks the outputs after its checkout. It
    runs on a Linux runner or a GitHub-hosted Windows or macOS one (`restored::unpacks_on`, #861; `schema::hosted_macos`
    accepts `macos-latest` and `macos-<n>` with `-large`, `-xlarge` or `-intel`). A Windows job restores with
    `enableCrossOsArchive: true` and reads the tar at `$(cygpath -u "$GITHUB_WORKSPACE")/../../../.cache/cigen/outputs`,
    where `actions/cache` puts a hosted Linux producer's `~/.cache` (its paths are relative to the workspace), and the
    run artifact through `cygpath -u "$RUNNER_TEMP"`. A macOS job unpacks with `gtar`. Both carry the four steps inline
    with their own dialect (`restore_scripts::unpack_on`), so Linux jobs' steps and the shared files don't change. A
    producer off a GitHub-hosted Linux runner (`schema::hosted_linux`: `ubuntu-latest` or `ubuntu-<yy.mm>`, with
    `-arm`) saves from another layout, so on Windows or macOS the tar would land elsewhere. `Graph::restored` leaves
    that edge out (`restored::unpacks_from`), so the producer runs whenever the job does and the job takes the run
    artifact; `cigen generate` warns (`GITHUB_ARTIFACTS_HANDED_TO_NO_JOB`). The unpack still fails closed with "its
    cache entry is gone" as the backstop (`tests/artifacts_restore_os.rs`, `restore_scripts_os_tests.rs`). mockci models this: a Windows restore of a Linux entry needs `enableCrossOsArchive`
    (the version adds `windows-only`), a Windows workspace is `D/a/repo/repo`, an entry from a hosted Linux or macOS job
    lands three folders up, and a macOS job has `gtar` and a `tar` that refuses `--skip-old-files`, as bsdtar does. Proved
    on real runners in cigen-dev/restore-os-consumers-probe: run 49813554480 ran all three jobs, then run 49815934721,
    after a change to the tests only, skipped `build`, and `windows-latest` (windows-2025-vs2026) and `macos-latest`
    (macos-26-arm64) each restored its entry and ran on its outputs. The
    job unpacks: the artifact when it ran, the exact matched entry when the plan skipped it (only over a restored edge,
    `after_checks::restored_needs`, sent as `JobDefinition.restores` and `--restores`), and fails closed when one is
    missing. It first deletes any tar a self-hosted runner kept, compares the restore's `cache-matched-key` with the
    planned key (a miss only warns), checks the tar's last member, a manifest of every other member and their count written by the pack, against what it holds (#741: tar unpacks a tar cut at a member boundary without an error; corruption inside a member is left to the cache's compression checksums, zstd on GitHub and gzip on CircleCI), checks the tar holds every output, deletes what git doesn't track under each
    output (`git clean -ffdxq`, so a kept workspace's copy from an earlier job can't win), and unpacks with
    `--skip-old-files`, so its checkout's files win. The pack lists paths literally (`GIT_LITERAL_PATHSPECS`), each
    file once, and refuses a git repository or a submodule in, at or above an output; the unpack refuses an output at
    or under a symlink in the dependent's checkout (the shared templates in `src/outputs.rs`, filled for GitHub by
    `planner/restore_scripts.rs` and tested in bash by `restore_scripts_tests.rs`). The unpack and pack steps run
    those scripts from `.github/cigen/outputs-{unpack,pack}.bash`, written only when a step runs one and starting with
    `set -eo pipefail`, and inline in a job that can't read the shared files (`scripts::step_scripts`): the unpack was
    about 4.3 KB in every job that takes outputs. A job that reads the shared files and isn't in a container gets each
    producer's outputs with one step, `Get <producer>'s outputs`, through the local composite action
    `.github/cigen/outputs-get` (`planner/outputs_action.rs`, #755). The action clears, downloads, restores and unpacks.
    Its inputs are strings, so every condition compares a flag with `'true'`; the caller passes `'true'` or `'false'`
    and the job's id (`job`, for the errors, since `github.job` inside a composite is the caller's), and every run step
    names `shell: bash` (`outputs_action_tests.rs`, `tests/outputs_get_flags.rs`). mockci runs a composite step's
    `continue-on-error`. Probed in cigen-dev/windows-shared-scripts-probe's OUTPUTS workflow: run 49343764213
    downloaded a producer that ran, run 49344023428 restored one the plan skipped (the download skipped on `ran: 'false'`),
    and run 49344234113, with the producer failing, ran neither consumer. A job in a container carries the four steps
    inline. The clear, one `rm -f`, is inline in those jobs, since the check would be
    longer. The job checks each file's SHA-256 after its checkout (`shared_files::insert_check`), so an edited unpack,
    the check that fails closed, fails the job rather than run unchecked (`tests/shared_script_checks.rs`). Any other
    dependent gets nothing, and the producer runs whenever that dependent does; `cigen generate` warns about it and about a producer that
    saves no record of its own (`GITHUB_ARTIFACTS_HANDED_TO_NO_JOB`, `planner/artifact_warnings.rs`). `cigen validate` refuses an artifact's
    `retention`, a path outside the checkout or in `.git` (also empty, a glob, a leading `:`, a `.` or empty part), `artifacts:` beside a `pass_store` or on a matrix job, and a step's own
    upload named `cigen-outputs-...` (`invalid_artifacts`, `src/config/artifacts.rs`). It also refuses two producers
    whose outputs overlap for a job that needs both (`src/config/artifacts_overlap.rs`): each unpack clears its outputs
    first, so the second would replace the first's files. Which edges are
    restored is one rule in `src/planning/restored.rs` (`Graph::saves_own_record`, `receives`, `restored`, `edges`),
    which the GitHub provider's `Planning` calls and the local `cigen plan` (`src/planning/local.rs`, whose jobs get
    `restores` in `github_workflows`) and `cigen replay` read: a restored producer looks up its key and may skip while
    the job runs, and replay reports it as `restored_while` (`tests/plan_local_restores.rs` checks the local plan
    against the generated decide step, and a change to the producer's inputs runs both).
18. The install step downloads the release whose version generated the workflow, with the asset names of the
    v0.2.0 release workflow (PR #23), the first release with those assets. A workflow generated by an unreleased build
    (from source, on `main`) fails at that step until its version is released. Set `CIGEN_RELEASE_URL` on the runner to
    use a mirror.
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
23. Resolved (PR #51): a job running GitHub's own matrix through `github: { strategy }` gave every entry the
    same hash and skip key, so an entry that failed reused the pass of one that succeeded (#43). The generated hash
    step now passes `toJSON(matrix)` to `cigen hash --matrix`, which mixes the entry into the job's hash. The CircleCI
    provider can't express a matrix or job parameters through its passthrough, and cigen's own `matrix:` gives each
    combination its own job, so neither has the hole.
24. Resolved (PR #53): `tests/docs_examples.rs` read the case studies (PR #40) and the compare pages (PR #55), but
    cigen's own `test` job didn't have them as inputs, so a commit that broke one of their configs alone would have
    skipped the test that checks it. The test now checks that every file it reads is an input of that job.
25. Resolved (PR #482) for `skip: planner`: under a GitHub merge queue, a job whose inputs a pull request changed ran
    three times: on the pull request, in the merge group (whose `gh-readonly-queue/...` branch can't read the pull
    request's cache scope), and on `main` after the merge (which can't read the merge group's). The merge group's gate
    now uploads `cigen-passes-<attempt>`, a `<job> <hash>` line for each job it records (written by the job's record
    step with the Actions cache, so a planned job costs about 3,130 bytes, about 215 more than without a queue: #490; by a list
    step from the record hashes with a pass store), and `main`'s planner finds that
    run through the Actions API (`cigen plan --github-queue-run`), skips each job whose line holds exactly its planned
    hash, and records it. Every doubt fails open, and only a job that reads nothing of the `github` context or the
    `GITHUB_*` variables but what every event shares (an allow-list), as its workflow's `env` and every job it needs
    don't either, is handed on: any other runs on `main`. The in-job flow still runs such a job on `main`; the queue still runs
    it after the pull request (DIRECTION.md, "Merge queues").
26. Resolved (PR #92): the CircleCI provider dropped every key of a job's `circleci:` block except `resource_class`,
    `parallelism` and `type`, without a warning, so `circleci: { environment: … }` vanished.
27. Resolved (PR #87): the GitHub skip flow recorded a pass under any trigger. Its marker was saved by
    `actions/cache@v4`'s post step whenever the job succeeded after a miss, whatever `github.event_name` was, so a
    workflow on `issue_comment`, `pull_request_target`, `workflow_run` or another trigger that runs on untrusted input
    saved markers into the default branch's cache scope, which every pull request and push reads. The flow now restores
    with `actions/cache/restore` and saves with an explicit `actions/cache/save` step, and both the record and save
    steps run only for `push`, `pull_request`, `merge_group`, `workflow_dispatch` and `schedule`
    (`tests/skip_untrusted_triggers.rs`).

28. On CircleCI, anyone who can push can write a pass that `main` will trust. Pass keys name the branch, and a pipeline
    looks up its own branch's and then `main`'s, so a pass recorded by an ordinary branch build never counts on `main`
    (until #73 the key had no branch, and a pass on any branch was reused on `main`). But CircleCI's cache is shared
    by every branch, and a branch whose config saves a cache under `main`'s key isn't stopped. An HTTP pass store
    (`pass_store: { url }`) closes this: only a pipeline whose checkout and config both come from the default branch
    writes trusted passes (DIRECTION.md, "Pass stores on CircleCI"); S3 on CircleCI isn't built. The default branch
    is `main` unless `default_branch:` names another (#1087). The same holds for the kache module's remote on CircleCI: a branch that edits its own config can
    drop the read-only setting, so with write keys the bucket's policy is the only boundary. Restricting them to
    `save_branch` with a context doesn't work: cigen attaches a job's contexts to every run, and a context restricted
    to one branch fails every other branch's workflow as unauthorized.
29. Resolved (PR #99): on CircleCI, a job with `parallelism` never recorded a pass, so it always ran: each container
    would save its own cache, and one container passing doesn't mean the job did.
30. Resolved (PR #93): a CircleCI job with no `image` and no executor in its `circleci:` block ran in `ubuntu-latest`,
    the default `image` (a GitHub runner label), as a Docker image that doesn't exist. It now runs in the setup job's
    pinned `cimg/base`.
31. A floating Rust channel is resolved by fetching `static.rust-lang.org` when the job is hashed. Under the planner
    only the plan fetches: it hands each job the manifest checksums it hashed (`rust_channels_<job>` on GitHub, only
    for a job whose modules float a Rust channel or that needs one, `JobDefinition.rust_channels`,
    `CIGEN_RUST_CHANNELS` in the job's `environment` in CircleCI's `planned.yml`), and the job hashes those. Without the
    planner (`skip: in_job`, or an unplanned CircleCI pipeline), a runner that can't reach the dist server runs every
    job using one (with a warning), unless `CIGEN_RUST_DIST_URL` names a mirror it can reach. Before recording, a module
    job runs `cigen check-toolchains`: if rustup's `update-hashes` file for a channel doesn't start with the checksum
    the job hashed, or is missing, or the file the hash step wrote (outside the checkout) is gone or names another job
    hash (`--hash`, from `JOB_HASH` on GitHub and the hash file on CircleCI), it records nothing and warns
    (`tests/floating_rust_toolchain_check.rs`). A CircleCI job with `parallelism` records through its
    `cigen_record_<job>` job: each container persists its `update-hashes` to the workspace
    (`/tmp/cigen/gate/<job>/toolchains/<node>`, below its gate markers, which the gate counts alone), and the recorder
    checks every container's, recording nothing if one is missing or differs. A toolchain file must name a `channel`
    (the module refuses one that doesn't), and the install step runs `rustup update` on it, since
    `rustup toolchain install` keeps an older channel the runner image already has. Toolchains installed by a step, not
    the module, aren't resolved. Replay resolves by commit date, not push time, and needs the release list
    (`--no-resolve` otherwise). The `node` module's loose versions resolve the same way, from
    `nodejs.org/dist/index.json`, with the same limits. Image tags resolve to digests, with the limits in known
    problem 1.
32. Resolved (#97): a tracked symlink to a directory failed `cigen hash` ("Is a directory"), so every job whose inputs
    matched it failed to hash and ran, and replay counted it as run. A link to a file hashed only its target's content,
    not the link. Outside git, symlinks weren't listed at all. Links now hash by their text and their target (see
    "Symlinks" above).
33. Resolved (PR #117): on CircleCI, the instances of a cigen `matrix:` job hashed without their entry, as the matrix
    job is written (its `${{ matrix.* }}` inputs unexpanded), so two instances got one hash. The setup job's hash
    didn't match the instance's, so instances never skipped, but anything that made the keys agree would have been a
    false skip.
34. Resolved (PR #125): the setup job built the continuation's parameters JSON by putting each string value inside
    quotes, so a value holding `"` or a newline made the JSON invalid and the pipeline never continued, and a backslash
    arrived as a JSON escape (`a\tb` as a tab). Each value is now read from a quoted heredoc (ended by a line holding `<< pipeline.id >>`) and written with
    `jq`; not
    through `environment:`, where CircleCI sets an empty value to `<nil>`.
35. Resolved (PR #137): on CircleCI, a job that used an orb's command (`node/install`) skipped like any other, but the
    orb's commands aren't in the generated config, so whether they use a pipeline value couldn't be seen: a latent false
    skip. Such a job now always runs, unless the orb is listed in `circleci: { orbs_without_pipeline_values }` and
    pinned to an exact version.
36. Resolved (#115): on GitHub, a loose Node version (`22`, `lts/*`, an `engines.node` range) was hashed as the
    newest release in nodejs.org's index, but `actions/setup-node` installed the newest one in its own manifest, which
    lags nodejs.org by hours, so a job could pass on an older Node than its hash named. setup-node now installs the
    release the hash step resolved, and a planned job the release its plan hashed.
37. On GitHub, the Actions cache store can't keep untrusted code from writing a pass. A workflow in the repository
    (cigen's or not) that runs a pull request's code under `pull_request_target`, `issue_comment` or `workflow_run` runs
    in the default branch's cache scope, and that code can save to the cache directly (publicly described as GitHub
    Actions cache poisoning), so it can save a pass key `main` will trust; cigen's own save steps stay out of it (known
    problem 27), but they can't stop other code. The HTTP store's server checks the run's event and refuses such
    records (`tests/pass_store_pull_request_target.rs`), but it keeps only `skip: planner` workflows' passes.
    `cigen generate` warns when one of cigen's own workflows has such a trigger and a job checks out the pull request's
    code (an `actions/checkout` or `checkout:` `ref` naming `github.event.pull_request.head.*`, `merge_commit_sha`,
    `github.head_ref`, `github.event.workflow_run.head_*`, `refs/pull/` or `pull/`) while any job's passes are in the
    cache (`tests/untrusted_checkout_warning.rs`); it can't see other workflows, a `run:` step that checks the code out
    itself, or a cigen workflow called (`workflow_call`) from one of those triggers.
38. Resolved (PR #172): a cigen `matrix:` value that was a whole value where GitHub's workflow schema reads a boolean
    or a number (`continue-on-error`, `timeout-minutes`, `strategy.fail-fast` and the like) went in as text
    (`continue-on-error: 'false'`), and GitHub refused the whole workflow file as invalid ("Unexpected value 'false'",
    [run 47463732213](https://github.com/DocSpring/cigen/actions/runs/47463732213)). A whole boolean or number value now
    keeps its YAML type at exactly those keys, and stays text everywhere else (`env`, `name`, `runs-on`), as GitHub
    reads them (`tests/matrix_typed_values.rs`).
39. An action from another repository by tag or branch (`actions/setup-node@v4`, `@main`) is now hashed by the commit
    the ref points to when the job is hashed (`src/hashing/floating/action.rs`: one git protocol v2 `ls-refs` request
    per distinct ref, to `GITHUB_SERVER_URL`, and to github.com only when that server, asked without a token, has no
    such repository (404; GitHub answers 401 there, so a GitHub Connect action never resolves), 2 s each and 10 s of
    request time in all, answers capped at 1 MB, with `CIGEN_ACTIONS_TOKEN` for private repositories, sent to the first
    server only; a ref that can't be resolved, or names both a tag and a branch, hashes a value used once, and the job
    runs). A plan hands each job the commits it hashed (`action_refs_<job>`, `CIGEN_ACTION_REFS`), and
    a step's `uses: docker://image:tag` resolves like an image tag (`tests/action_refs.rs`). The `uses:` a remote
    composite action makes in turn were hashed by name only, so a nested action by tag that moved didn't rerun the job.
    Resolved (unreleased, on main, #859): `action_images.rs` reads each nested `uses:` at the outer action's commit
    and resolves its ref like a top-level one, recursively (a cycle, more than 10 deep, a nested `./path` or an
    expression makes the job unhashable); the nested commits are noted, so the plan hands them on and `actions_moved`
    checks them again (`tests/nested_remote_actions.rs`). A remote Docker action's image
    is resolved (unreleased, on main, #851): `src/hashing/floating/action_images.rs` reads its `action.yml` and
    Dockerfile at the commit (`action/files.rs`, cached by commit, `CIGEN_ACTION_FILES` in tests) and looks up each
    tag; a file it can't fetch makes the job unhashable. The refs, then the files, are fetched up to 8 at once before
    hashing (unreleased, on main, #853: `floating::prefetch`, per job and once for a whole plan), each batch's wall
    time counting once toward the 10 s; hashing reads the caches in order (`tests/parallel_action_lookups.rs`).
    Reusable workflows
    (`jobs.<id>.uses`) aren't resolved; their callers always run. The runner downloads an action at job start, after the
    plan, so a planned job's hash step asks again: a ref that moved since the plan, or that can't be checked, makes the
    job record no pass (`cigen check-toolchains` reads `actions_moved` from the hash step's file), and it runs again.
    Only a ref that moves away and back between job start and the hash step (or, without the planner, moves in those
    seconds) can still record a pass for code its hash doesn't cover; pin by commit SHA to close it. Replay can't know
    where a ref pointed in the past, so it counts such jobs as running on every commit unless `--assume-fixed-images`.
40. Resolved (PR #190): background steps and parallel step groups weren't run end to end, so the `wait-all:` before
    the record step was checked only in generated YAML. mockci now simulates them, and
    `tests/github_background_steps.rs` runs generated jobs with background steps in both skip modes: a named wait
    brings in the step's files, a rerun skips, and a background failure fails the job at the wait and records no pass,
    as it does with no wait of its own, where only the `wait-all:` cigen inserts stops the pass.
41. Paths an action or a step computes at run time (from variables, inputs or command output) without naming the action
    path, and absolute workspace paths (`$GITHUB_WORKSPACE/...`, `/github/workspace` in a Docker action), aren't
    followed; the job is hashed without what they reach. A local action's own action path is the exception: it's read as
    the action's own directory (a nested action's own, #390), and unless every mention of it is placed, the job is
    unhashable (`src/inputs/named/action.rs`, `src/inputs/named/action/reach.rs`). A mention is placed only as a plain
    spelling followed by `/` and a literal relative path that ends the word and names a file a shell runs (never a
    directory); from a step's `run:`, a `..` may reach a shell script elsewhere in the repository, which is hashed by
    its git path and checked as the action's own files are, while a path out of the repository is unhashable. A `cd` to
    the action path is unhashable (round 2 of the review of #419: a script run there builds paths from it at run time).
    The action's other files keep to a literal file under its own directory. Nothing else in the `action.yml` may
    compute a path (`..`, `dirname`, `realpath`, `readlink`, a `%`, `#`, `/` or offset expansion), use an input outside
    a step's `env:`, set from an input a variable that changes what runs or where it looks (`PATH`, `BASH_ENV`,
    `CDPATH`, `LD_PRELOAD`: the names `strict::variable_changes_commands` lists for plain steps), or paste
    `${{ env.… }}`; a local action passed the action path in its caller's `with:` or `env:` is unhashable too, though
    only for a spelling cigen sees (`$GITHUB_ACTION""_PATH` passed as code and run with `eval` isn't). Any other input
    in a step's `env:` only sets a variable, so a path held in it is followed only when the caller's `with:` names it
    from the workspace, as for any step. A local action hashes only when it's YAML and POSIX shell: any file besides its
    `action.yml` that isn't a UTF-8 shell script (`.sh`, or a `sh` or `bash` shebang) or a `Dockerfile`, and any shell
    file holding one of those or `$0` in any form, `BASH_SOURCE`, `BASH_ARGV0`, `caller`, `declare -F`, `/proc/`, `ps`,
    `__dirname`, `__filename` or `import.meta`, makes it unhashable, so a JavaScript, Python or PowerShell action always
    runs unless its `uses:` step has `trust_inputs`. A literal file named through the action path counts only as the
    command itself with a `sh` or `bash` shebang or none, or after `sh`, `bash`, `source` or `.`
    (`src/inputs/named/action/position.rs`); only composite and Docker actions hash, and a Docker `entrypoint` only as
    `sh` or `bash`. Each step of a local composite action is read as a step of the job
    (`src/inputs/steps/action_steps.rs`, #722), so the strict reader sees its `run:` with its own `shell` and
    `working-directory`, a nested local action is read in turn (once, if it uses itself), and a refusal names the
    action's file and step. `${{ inputs.<name> }}` is the caller's literal `with:` value or the input's literal
    `default`, else an expression cigen can't see. These routes are still known to false-skip: a run step's `shell:`
    other than bash or sh (`python`, `python {0}`), which reads the step and the files it names as another language; a
    backslash-continued line, a backtick, or a `(` or `{` inside a word before the action path, which hides what runs
    the file; a path to the action's files relative to the workspace (`python3 .github/actions/x/main.sh`), a bare name
    under a `working-directory:` into the action, or such references inside the action's shell files, none of which name
    the action path; a runner called `sh` or `bash` that isn't the system's (the action's own `bin/sh`, a copied binary,
    a `PATH=` before it), and aliases and functions named `sh`, `bash` or `source`. The shell can also find its own
    place in ways a list of words can't fully cover, and a script that does so may false-skip. A path reached without
    naming it (`eval "P=\$GITHUB_ACTION""_PATH"`, `env | grep`) isn't seen.
42. Resolved (PR #179): a job whose `checkout:` set `ref` hashed the ref's files in its own skip flow (`skip: in_job`,
    or the planner's fallback), not the commit it ran for, so a commit that changed the job's steps or inputs could skip
    on the ref's old pass; `path`, `repository` and `github-server-url` (the hash read the workspace root, not the
    checkout), `sparse-checkout` (the hash missed what the sparse set leaves out, `.cigen/` included) and `submodules`
    (a commit that only moved a submodule's pin) did the same, and so did an `actions/checkout` step with those inputs
    in the job's own steps. `src/checkout_options.rs` now lists those options, an unknown option and an expression in
    any option that may change the files, once for both modes and for both places: such a job gets no skip flow
    (`AlwaysRuns::CheckoutElsewhere`), every job that needs it always runs, the planner leaves it out with the same
    reason, and `cigen explain` says it never skips (`tests/checkout_moves_the_tree.rs`, both modes: a checkout step's
    `ref` that moves to a failing commit runs the job on an unrelated push).
43. Resolved (PR #192): a job in a workflow stage that needs another stage needed that stage's jobs in the generated
    CI, but its hash and skip flow read only the `needs:` it wrote, so a change to an earlier stage's job left it
    skipping on a stale result, in CI and in `cigen replay`. The hasher, the skip flow and replay now read each job's
    needs as generated, stage needs included (`orchestrator::generated_needs`; `tests/stage_needs_hashed.rs`).
44. Resolved (unreleased, on main): a local Docker action was hashed by its files, not by the image they name, so a
    Dockerfile `FROM` without a digest, or `image: docker://x:tag` in its `action.yml`, could start running a new image
    with no change to the hash. Now `Named::docker_images` (`src/inputs/named/directory.rs`) looks up the
    `docker://` image and every image the Dockerfile pulls (`steps::dockerfile_references`, #808's reader, with no
    build arguments) by digest, beside the action's files; one it can't read makes the job unhashable. A step's own
    `uses: docker://x:tag` already resolved its tag (see 39). Tests: `tests/docker_action_images.rs`.
45. Resolved (PR #133): cigen's own CI missed inputs its jobs read, so each of these would have skipped with the file
    changed. `clippy` (`--all-targets`) didn't hash the tests or `.clippy.toml`. `test` didn't hash what `include_str!`
    compiles in (the modules' `SKILL.md`, the CircleCI provider's `shallow_checkout.yml`), `install.sh`, the scripts and
    fixtures the tests read, or the generated workflows mockci loads. `tests/own_ci_inputs.rs` changes one file from
    each input group in a copy of the repository and checks the job's hash changes.
46. Resolved (issues #258, #1015, #1019): a runner cigen hashes as unresolved (an expression runner with no
    `runner_platform`, or a stated one reading GitHub's `matrix`, `needs` or `strategy`) found the old pass and
    skipped when it moved. A move from x64 to arm64 on the same OS runs since the in-job skip key became
    `job-skip-<runner.os>-<runner.arch>-<job>-<hash>` (#258, `tests/runner_arch_key.rs`). A move to another label
    on the same OS and architecture (`ubuntu-22.04` to `ubuntu-24.04`) runs since #1015: a job's hash step passes
    what its expression runner resolved to (`--runs-on`, from `CIGEN_RUNS_ON_<n>: ${{ toJSON(<expr>) }}` in its
    `env:`, never in `run:`), and the hasher mixes any value it's given (`hashing/runs_on.rs`). An unstated runner
    every job can evaluate alike (only `github`, `vars`, `inputs`, and no `environment` covering a `vars` reader)
    goes to every hash step (`RunsOn::of`), so the jobs that need it rerun too. Any other one is separate
    (`planning::runners`): its own job's step evaluates it (`schema::runs_on_value_in_job`), and one reading what
    GitHub doesn't give a `runs-on` gets a value used once, so it runs. The job publishes the value as
    `cigen_runs_on_<n>` (a value used once for a GitHub matrix), and every job whose hash covers it reads it from
    its direct needs (`needs.<id>.outputs.cigen_runs_on_<n>`, first non-empty by id) into its hash step's `env:`
    and publishes it again, so jobs that need it through others rerun too (#1019). An empty value (a need
    skipped or cancelled, or never set) hashes as a value used once. The planner runs before a separate
    runner's job, so it leaves out every job whose hash covers one (`NEEDS_SEPARATE_RUNNER`, naming the runner
    and how to plan it again). A planned job's move from one label to another
    already ran: the planner plans an expression runner only when it states `runner_platform` and reads `github`,
    `vars` or `inputs`, and hashes the label it resolved to. A label that two architectures serve is 49. Tests:
    `tests/in_job_runner_moves.rs` (a quote and a newline in the value, `env:` only, an environment's runner,
    a dependent), `tests/runner_dependents.rs` (a runner reading `needs`, in the job and under the planner, an
    empty value), `runs_on_tests.rs`.
47. Resolved (PR #424): on CircleCI the generated steps wrote their state under `${TMPDIR:-/tmp}` while the cache,
    workspace and `checksum` paths read the literal `/tmp`, so a job whose `TMPDIR` was elsewhere (a macOS executor)
    failed at the gate's `persist_to_workspace`. The steps now write to `${MOCKCI_TMP:-/tmp}` (#422).
48. Resolved (#1004): a planned downloader that reaches the job it downloads from only through another job's `after:`
    could run while the plan skipped that job, and the download found nothing. `planning::downloads_across_after`
    names each such job that may upload an artifact the downloader could fetch: both names plain text and different
    is the only miss, and any action other than `actions/upload-artifact` or a step cigen expands may upload anything.
    It reads the downloader the same way: any action but checkout, `setup-*`, cache and upload (`NEVER_DOWNLOAD`),
    or a step cigen expands, may download anything; a download in a script goes unseen.
    The GitHub planner gets each as a `--needs` edge (`planner/plan_job.rs`), and `cigen plan` adds it to its needs
    (`planning/local.rs`), so it runs whenever the downloader does. A job checking its pass in the job can't make it
    run, and records nothing then (#279, known problem 51). Tests: `tests/after_upstream_download.rs`,
    `plan_local.rs`'s `a_job_downloaded_from_across_an_after_runs_with_the_downloader`.
49. Resolved (#1013): a planned job's pass key (`cigen/1/0/<job>/<hash>`) names no architecture, and its hash covers
    its runner's labels, not the machine they land on, so a label set that both x64 and arm64 machines serve reused
    one architecture's pass on the other. The plan looks a pass up before a runner picks the job up, so the key
    can't name the architecture. The planner now leaves out a job whose runner doesn't fix one (`planning::os::ARCH_REASON`, `schema::runner_arch_fixed`): a run is fixed by a label that names the architecture (`X64`,
    `ARM64`, `-arm`, `-intel`), or by one GitHub-hosted label on its own outside a group. `ubuntu-*` and
    `windows-*` count as x64 unless they say `-arm`, as GitHub gives Arm its own labels; that's an assumption.
    `macos-latest` doesn't count, since it moved from Intel to Arm once; a pinned macOS label does. A
    `runner_platform` with an architecture fixes every run, and its first step fails the job on another one.
    So does `github: { runner_labels: { <label>: <platform> } }` (unreleased, on main, #1107) for a job or split
    matrix entry whose every run is on that one mapped label, where the label doesn't fix an architecture itself
    (`schema::mapped_platform`, passed to the provider as `JobDefinition.label_platform` by `orchestrator::convert`;
    `planning::install::runner_platforms` and `runner_arch_fixed` read it, and the provider's
    `platform_check_step` checks it). The loader takes the key out of the `github:` block, so it never reaches
    the workflow (`config/lower/runner_labels.rs`), and refuses a value that isn't a platform, an OS other than a
    `ubuntu-`, `macos-` or `windows-` label's, or an architecture other than one the label fixes
    (`schema::mapping_error`). It's hashed on its own (`inputs::config_entries`), as the rest of the block is. An
    unmapped label, a mapping without an architecture, a label set, a group, or a matrix mixing a mapped label with
    others leaves the job out as before. Tests: `tests/runner_labels.rs`, unit rows in `schema/label_map.rs`.
    A job left out checks its own pass, whose key names `runner.arch` (#258). CircleCI hashes the
    `resource_class`, so only a self-hosted resource class served by both architectures has the same problem
    there. Tests: `tests/planned_runner_arch.rs` (mockci's `pool_arch` lands a self-hosted label set without an
    architecture on either), `runner_arch_key.rs`, unit rows in `schema/platform.rs` and `planning/os.rs`.
50. Resolved (#1009): a job whose own `if` may be false was excused whatever skipped it. The gate couldn't tell
    which part of the job's condition was false. The gate's check step now gets each job's own `if` as GitHub
    expressions evaluated in its run (`CIGEN_GATE_OWN`, `gate_own.rs`, rendered in `planner/gate.rs`): one per case,
    every need passed, a need skipped, a need failed, with the status functions set to match and `success() &&`
    first for an `if` with none. `JobOutcome::effective` reads the value for the case the run gave the job (a need
    failed or was cancelled, else one skipped, else all passed, over the jobs `before_with` names), and judges a job
    whose `if` was true there as a planned job or one the planner leaves out. Its needs count as `*` unless guarded, or as `!` when the `if` was true
    after a skipped need. A failed planner explains no skip of a job whose `if` was true after a failed need
    (`always()`). Only an `if` that reads `github` (but `github.job` and `github.action*`), `vars`, `inputs` and the
    gate's checked jobs' `needs`, with no `[...]` index, is evaluated again; any other one explains any skip, as
    before.
51. On GitHub, a downloader whose download may pass on nothing (`continue-on-error`, an `if`, a `pattern`...) behind a
    job that checks its own pass in the job and that it can't read never records its pass: a GitHub `strategy.matrix`
    producer (its instances share one set of outputs, so `cigen_ran` says nothing), or, for a downloader that checks
    its own pass in the job, a producer it reaches only through another job (GitHub's `needs` names only direct
    needs). It runs on every push, as `cigen replay` counts it. `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` warns. Let the
    planner plan the producer, or name it in `needs`.
52. The strict reader refuses a variable that names a config directory or module in the checkout only for the variables
    it lists (`XDG_CONFIG_HOME`, `PYTEST_PLUGINS`, `NPM_CONFIG_USERCONFIG`, `NPM_CONFIG_GLOBALCONFIG` and the rest in
    `strict/wrappers/kinds.rs`, which refuses any other `NPM_CONFIG_*` outside a short list): one it doesn't
    list may still point a program at a committed directory, which it reads without cigen hashing it. Refusing any
    value that starts with a tracked path needs the file list, which the strict reader doesn't have. A rule by name
    (every variable ending in `PATH` or `LIB`) would refuse a user's own `REPORT_PATH=tmp/report.xml`, since every
    assignment of a listed name is judged, so the list names each language's load paths instead (#592). A flags
    variable (`CFLAGS`) still reads a word on its own as a flag's argument (`-iquote lib`), since `-C target-cpu=native`
    needs it; only JVM and BEAM options (`Kind::Options`) refuse one. The other way,
    some common settings make a job always run though they run nothing from the checkout:
    `NODE_OPTIONS="--require ts-node/register"`, `RUBYOPT=-rbundler/setup`, `CC="ccache gcc"`,
    `tee "$RUNNER_TEMP/x.log"` and any write outside the project but the system files `strict/system.rs` allows (a
    here-doc into one of those too, since every here-doc is refused), and `export PATH="$HOME/.cargo/bin:$PATH"`.
    Reading a script stays best-effort, and the declared `inputs` are the contract. Routes still open in the write
    rules: a package manager is trusted with a subcommand on its table in `strict/wrapped/managers.rs`, and its
    configuration may still run a program (an `.npmrc`'s `script-shell`, a `bunfig.toml` preload, a kubeconfig's
    `exec`), as a build tool's words are targets in files the job declares; a program that runs a command line given as
    one
    word (`hyperfine '…'`, `watch '…'`, `tmux new '…'`, `nix-shell --run '…'`) and
    `python -m pkg.mod` running a module from the checkout aren't read; a build tool outside the list after a write
    (`npm run`, `cargo`, `meson`, `scons`) isn't refused (all three in #404); a program written in a file the step names
    (`mysql < file.sql`) isn't read; a committed symbolic link named like
    a log (`ci.log` pointing at `Makefile`) takes a write the reader counts as a log; any program cigen doesn't know
    as a writer (a build tool, a project script) can write a file a later command runs; and a write in one step is
    not known to the next. `scripts/corpus` measures what a change to the reader costs over checkouts of real
    projects (jobs that can skip, and why each other one always runs); it isn't run in CI.

53. **`cigen analyze` can't place findings in a few workflows GitHub reads.** Its position parser (saphyr-parser) is
    stricter than GitHub's in some layouts, such as a flow sequence whose `]` sits at its key's indent. Rules still run
    on the values, but those findings have line 1 and no edits, so an agent follows the prompt.

54. Resolved: a filter driver was hashed by its config, not by the program it runs, so editing a script its
    `smudge` ran in the repository, or `lfs.fetchinclude` and `lfs.fetchexclude`, never moved the hash. Now
    `hashing/files/objects/drivers.rs` reads the driver's `clean`, `smudge` and `process` commands and every tracked
    file they lead to with a strict grammar (each line blank, a comment, or plain words: no expansion, quote,
    operator, redirection, glob, `cd`, `pushd`, `popd`, or assignment before the command; `env`, an option holding a `/`, `-C`, `--git-dir`, `--work-tree`, `--directory` or `--chdir`; `exec` and `command` are read through). Each word naming a tracked
    file from the top level is hashed by content and read the same way, up to 32 files. Text outside the grammar, a
    path git doesn't track, or more files make the files that filter covers hash as a value used once. A bare
    untracked word is a program. `lfs.fetchinclude`, `lfs.fetchexclude` and a tracked `.lfsconfig` go into the `lfs`
    driver's text. Tests: `tests/hash_filter_driver.rs`.
55. **CircleCI tag pipelines use legacy job filters.** A workflow with `triggers: tags` gives its jobs
    `filters: { tags: { only: /.*/ } }`, the branch-and-tag filters CircleCI marks deprecated in favour of expression
    filters. If CircleCI removes them, `tag_pipelines::filter()` (the one place it's written, pinned by its unit test)
    becomes an expression filter that compares `<< pipeline.git.tag >>`, such as
    `filters: pipeline.git.branch != "" or pipeline.git.tag != ""` (compared, since GitHub OAuth projects read an
    empty value as true), and mockci's `tag_filter.rs` models that instead.

56. **A file a step writes outside the project can be read by a path inside a committed file.** This is a case of
    known problem 1's gap (files a named script mentions aren't followed), not a gap of its own. A step may write a
    file of content cigen didn't see in or under `/tmp` or `$RUNNER_TEMP`, or a log or report directly in the home
    directory, and its name is carried into the job's later steps, which may not name it other than to read or print it
    (`strict/carried.rs`). A build tool in a later step that reads it by a path written inside a committed file (a
    Makefile's `include /tmp/x.log`) isn't seen. In `sh tools/gen.sh > /tmp/x.log`, where `gen.sh` prints
    `tools/evil.mk`, editing `tools/evil.mk` doesn't move the hash, but `gen.sh` could as well run
    `make -f tools/evil.mk` itself, with no file outside the project: either way the script reads a file cigen doesn't
    follow. (With `cat tools/evil.mk > /tmp/x.log` the hash moves, since the step names it.) Closing this alone would
    mean refusing every program but a file utility after any write outside the project whose content cigen can't see
    (`cargo test 2>&1 | tee /tmp/test.log`, then `cargo build`), which would still leave problem 1 open.

57. **A CircleCI workspace root in the home directory makes its job always run.** A write of content cigen didn't see
    into a folder of the home directory is refused (`targets::outside_write`). The strict reader carries names across a
    job's `run` steps, but `persist_to_workspace` isn't one, so it can't tell a folder that step declares as its root
    (`root: ~/ws`) from any other. A job that writes its workspace there (`echo x > ~/ws/target`) never skips. A root
    under `/tmp` (`root: /tmp/ws`) skips, since anything but a dotfile there is written freely and its name carried into
    later steps.

58. Resolved: a script restored from a cache or an artifact outside a temporary directory wasn't seen, so an edit to
    the project files that filled it never moved the hash. A restore anywhere outside the project is now noted as one
    into `/tmp` is (`strict/restored.rs`): `~/.cache/d` and `/opt/d` count, each line of a `path:` list counts, and a
    glob counts from the folder before its first wildcard. Each hosted runner's home reads as `~`. A later
    word naming a path under one makes the job always run. A step cigen doesn't model may write anywhere outside the
    project (`steps/foreign.rs`). That's an action off a short list (`actions/checkout`, `actions/setup-*`,
    `actions/upload-artifact`, `actions/cache` with its save and restore, `actions/download-artifact`, and the setup
    actions the modules use), a local action that isn't composite, or a restore whose `path:` holds a variable, an
    expression or a glob from the root. On CircleCI it's `restore_cache` and an orb's command. A call to a config command isn't one (`Walk::own_commands`): its steps are read in turn. After
    one, a command that names a path outside the project makes the job always run. That's its program past any
    wrapper (`sudo /opt/d/x`), or any word it's given, an option's value included (`tsx /opt/d/x.ts`,
    `node -r /opt/d/hook.js app.js`, `make -f ~/d/Makefile`). A few utilities that never run their operands are
    exempt (`mkdir`, `cp`, `cat`, `ls` and the like, as in `sudo mkdir -p ~/.ssh`). Programs on `PATH` and in
    `/usr/bin`, `/bin` and the `sbin` folders still skip, and so does a script in the project. A CircleCI `attach_workspace` holds what the jobs it needs persisted, whose hashes
    are in its own, so it isn't noted. The cost: a job that caches `~/.local`, then names `~/.local/bin` in a command,
    always runs. `tests/restored_anywhere.rs` covers each case, and fails on main.

59. Resolved: extractors other than tar, bsdtar, unzip and 7-Zip weren't checked for member paths, so a committed
    archive could write an absolute or `..` member (as root, `/etc/apt/apt.conf.d/99x`) and an edit to the script it
    named didn't move the hash. `strict/writers/options/extractors.rs` now refuses an extraction by any program whose
    manual doesn't say it strips both, as `tar -P` is refused. Each was checked against its manual, and the installed
    ones tried with a crafted archive. GNU `cpio -i` 2.15 writes both by default; `--no-absolute-filenames` strips a
    leading `/` and `../` there, but older releases strip only `/`, so every copy-in is refused (`bsdcpio` too).
    `jar x`'s manual says nothing of member paths, and a hidden `-P` keeps both. Python 3.13's `-m tarfile -e` writes
    both (before 3.14 it has no filter), however the interpreter is spelled (`python3.12`, `py`, options before
    `-m`). `pax -r` writes absolute members, as its manual's `-s` example shows. `dpkg -x` and `dpkg-deb -x` hand
    the archive to GNU tar, which refuses `..` and strips `/`, but dpkg-deb's manual promises neither. GNU ar 2.44
    refuses an absolute member even with `P` ("use full path names"), and older releases needn't, so `ar xP` is
    refused and `ar x` isn't. The manuals of `unrar` (`x`, `e`), `unar`, `ditto -x`, `unsquashfs`, `cabextract`,
    `bsdunzip`, `lha` and `lhasa` (`x`, `e`) and `arj` (`x`, `e`) say nothing of absolute or `..` names. `lsar` only
    lists, `cpio -o` and `jar tf` extract nothing, and `python3 -m zipfile -e` strips both, as its documentation says. `tests/extract_member_paths.rs` covers each, and
    fails on main.

60. **A cgo build depends on the runner image, which the `go` module doesn't hash.** With cgo on (the default where a C
    compiler is found), `go build` and `go test` compile `.c` files and link with the runner image's C compiler and
    system libraries. A hosted runner label (`ubuntu-latest`) isn't resolved to an image version (known problem 1),
    so a new runner image that changes them doesn't rerun the job. Set `CGO_ENABLED: "0"` where the project doesn't
    need cgo, or run the job in a container `image`, whose digest the hash covers.
61. **A sparse planner can't load a linked `.cigen`.** With `planner: { checkout: sparse }`, a `.cigen` that links
    outside the checkout doesn't load, so every job runs. A local action's folder and a step's script through a link to
    a left-out folder are read from git (`hashing::resolve_path`, from `inputs/named/action/reach.rs` and
    `inputs/real_path.rs`), as are a local action through a link to its folder (`uses: ./acts/check`,
    `acts -> .github/actions`, resolved by `real_path` in `inputs/named.rs`) and a step's script through a link to a
    left-out submodule, which counts its pin (`real_path::tracked`; `tests/sparse_link_shapes.rs`), and a path through
    such a link that a reader names as written is `Unreadable` (`tree/through.rs`), so the job runs rather than skip
    without the file.

62. **`main` after the queue can't see every read of the event or ref.** A job is handed on only when its config, its
    workflow's `env` and `defaults` and every job it needs read nothing of the `github` context but what every event
    shares, nor the checked-out branch through the git commands and files that name it (PR #482). It doesn't see:
    git through a shell variable, function or alias; `git log --format=%(decorate)`; the branch file read by a path the
    shell builds (`"$(git rev-parse --git-dir)/HEAD"`); a tool that reads the branch itself (`setuptools-scm`,
    `gh pr view`); an action, a script file or a Makefile the job runs; a git command naming a branch that only one
    event's checkout fetched (`origin/main`). Such a job, if it does work only on `push`, skips on `main` on its merge
    group's pass, and that work never runs for the hash. A step-level `if:` in the config, or any mention of the
    variable or a counted git command in the job's config, puts the job back on `main` (skipping.md, "`main` after
    the queue").
63. **The node module can't see Yarn's and Corepack's files above the checkout.** Yarn reads `.yarnrc` and `.yarnrc.yml`
    in every folder from where it runs up to the filesystem root, and in the home folder and `/etc`; Corepack reads each
    `package.json` and the first `.corepack.env` up to the filesystem root. The module checks them from `path` up to the
    project root, and tracked ones under `path` (`node/yarnrc.rs`, `node/corepack_scope.rs`), but not above the
    checkout, nor untracked ones a step writes under `path` before Yarn runs. A hosted runner's fresh checkout has none
    of these; a self-hosted runner's home folder or work folder can (#594).
64. **Some routes into a container always run where they could be read.** A mount or `docker cp` source spelled with
    `$PWD` or `$(pwd)` is refused by the strict reader (trusted, it isn't read), and `docker cp -` reads only a file
    its input is redirected from (`< ci/files.tar`), not a pipe. Other programs that run containers or commands (`finch`,
    `script -c`, `su -c`) aren't read: a project file they hand over doesn't change the hash. A compose file's
    long-form bind with no `type` is left out, as compose's schema refuses it. Variables cigen can't see (a CircleCI
    context's or project's, a self-hosted runner's own) are taken as unset, `COMPOSE_FILE` among them (#650).

<!-- 65 was the Starlark memory problem, fixed in #678. Numbers are not reused. -->

66. **cigen doesn't check that a built image is still in the registry.** A job that runs in an image built in the
    workflow (`image: { built_by }`) pulls the tag the build job pushed when its pass was recorded. If the registry
    deletes that image (a retention policy) while the pass stays, the build skips and the job fails to pull. A pipeline
    with `skip_cache` set reruns the build.
67. **Two configs in one repository share the skip actions, and the last one generated wins.** Every config whose
    output is the repository's root writes `.github/cigen/skip-start/action.yml` and `skip-end/action.yml`. When two
    of them are generated by different cigen releases whose action text differs, the second `cigen generate`
    overwrites the first's actions, and every skip job of the first config's workflows fails its digest check (it
    runs no steps and records no pass, so it never skips falsely) until that config is generated again with the same
    release. Generating every config with one cigen release avoids it (#628).
68. **A remote composite action's steps are only checked for downloads.** A local composite action's `run:` steps go
    through the strict reader like the job's own (#722). An action from another repository is hashed by its commit,
    and its `sh` and `bash` steps are checked only for a download piped into a shell or interpreter or run by the
    name it was written to (`fetched_runs`), an unlisted download, or a package runner at the registry's current
    version (#926, `refusals::download_run`, called from `action_images::composite`). `${{ inputs.X }}` takes the
    caller's literal `with:` value or the input's literal default, and counts as pinned unless it's `latest`, `*`,
    `stable` or empty (`action_images::inputs`). Any of those makes the job run every time. Other run-time downloads
    (a file run by another name, an environment variable naming a version, a JavaScript action's own fetch) still
    change what the job runs at the same hash. Such an action needs a pinned `version:` input, a reason in `trust_inputs`, or vendoring as a
    local action.
69. **An exact package pin doesn't fix the package's own dependencies.** `npx prettier@3.3.3`, `pnpm dlx
create-vite@5.5.2` and `uvx ruff@0.6.9` read as pinned (#715), but the runner resolves the package's dependencies
    when it fetches it. A dependency's version range (eslint 9.0.0 depends on `espree` by a caret range) can then pick
    a new release at the same hash. Most tools people run this way bundle their dependencies or have none, so it's
    rare. `npx --before=<date>` and `uvx --exclude-newer <date>` freeze the whole resolution, and cigen could count
    either as a full pin.

70. **The planner assumes a hosted Windows image's git settings.** It hashes a job on `windows-latest`,
    `windows-20xx` or `windows-11-arm` with `core.autocrlf=true` (`HOSTED_WINDOWS_CHECKOUT`, as GitHub's images had on
    12 December 2026). A job whose runner differs hashes to something else in its own run, so it runs. But if GitHub
    changed an image's settings after a pass was recorded, the plan would still find that pass and skip the job without
    starting it, so the change goes unseen until an input changes: the same as any other change to a hosted runner
    image, which cigen doesn't hash.
71. **A job's `triggers:` on GitHub Actions match names without regard to case.** GitHub's branch and tag filters in
    `on:` are case-sensitive, but `==` and `startsWith` in an expression aren't, and nothing in an expression compares
    with case (`src/config/github_job_condition.rs`, #833). So a job with `pushes: ['**', '!main']` is also left out on
    a push to a branch named `Main`, and the gate counts that skip as explained, like any other left-out job
    (`tests/github_job_triggers.rs`, `names_match_without_regard_to_case`). A pattern that takes a name takes its other
    cases too, so the job can also run where the workflow's own filters would differ only in case.
72. Resolved: an untracked script git doesn't ignore counted as hashed (`steps/scripts.rs`, #622), since the usual
    flow writes a script, generates, then commits both. `cigen hash` walks the steps again in the job's own checkout:
    a script absent there is unplaced, so the hash is used once, and one present but untracked is hashed from that
    disk. The hole was the planner, which hashed its own runner's copy for a job on another runner. A plan's hashers
    (`job_hashes` with `Runs::Elsewhere`; `cigen plan local` hashes `Here`) now meet any file with no index entry,
    whatever its name, as unreadable (`FileHasher::for_another_runner`), and the planner leaves the job out
    (`unplanned::Reason::ReadsUntracked`), so it hashes the file itself. Tests: `tests/untracked_scripts.rs` (never
    committed, brought in by an earlier step, on the job's own disk, a plan on another runner's disk) and the
    non-UTF-8 name test in `hashing/files.rs`.
73. **The search for env-file writes reads prose in code files as code, and refuses a program a command names.** In a
    Python, Ruby, JavaScript, TypeScript or stylesheet file, a line that names a runner counts as a run (#793), and
    only a line that starts with `#` or `//` is a comment (`reach::comment`). So `make` in a docstring or in a
    `/* */` block comment leads to the `Makefile`, and the step is refused when the `Makefile` leads to a write. A
    script that runs `"$chrome"`, where `chrome=$(python3 tools/find_chrome.py)`, is refused as running a path cigen
    can't see. Both refusals are sound, so neither is a false skip. Telling prose from code needs each language's
    string and comment grammar, since a `/*` inside a string isn't a comment, and a printed path may name a project
    script. A large public project's CI hits all three. The way out is `trust_inputs` on the step, with the files it
    reaches in the job's `inputs` (the prose example in `docs/src/content/docs/inputs.md`, "`trust_inputs` on a
    step").
74. **A `make` a program runs reads the whole makefile.** The search for env-file writes reads only the recipes a
    `make X` reaches when it finds `make X` in shell text (`env_files/make_goals.rs`). A JavaScript or Python file
    that runs make (`spawn('make')`, `subprocess.run(["make", target])`) gives no goals cigen can read, so every
    recipe counts, and one that writes `$GITHUB_ENV` refuses the job's later steps. A package script that runs a
    JavaScript build file hits this. The refusal is sound, so it's no false skip. Reading goals out of each language's
    call forms would fix it.

## Next

More modules: a Redis pass store. See "Modules" in DIRECTION.md.
