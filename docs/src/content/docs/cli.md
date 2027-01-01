---
title: CLI
description: cigen validate, generate, hash, explain, expand, modules, plan and replay, with every option.
---

```text
cigen [-v | -vv] <command>
```

`-v` prints progress and `-vv` prints debug output. With no command, cigen runs `generate`.

## `cigen validate`

Loads the config, checks it, and lists every problem it finds, without generating anything. It exits non-zero when
there's a problem.

```sh
cigen validate                     # finds cigen.yml or .cigen/ in the current directory
cigen validate --config .cigen
cigen validate --format json       # the problems as data
```

| Option                  | What it does                                                                                                                                           |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `-c`, `--config <path>` | The config: a `cigen.yml` file or a `.cigen/` directory. Default: whichever `--base-dir` (or `.`) has.                                                 |
| `--base-dir <dir>`      | The project root, where input patterns, step paths and module files are looked up. Default: the folder that holds the config, where `generate` writes. |
| `--format <format>`     | `text` (the default) or `json`.                                                                                                                        |
| `--strict`              | Fail when there's a warning too (not `step_set_aside` or `input_glob_matches_nothing`), with `valid: false` in JSON.                                   |

`validate` checks the config against the project `generate` writes for: the folder that holds it, so
`cigen validate --config packages/x/.cigen` run from a monorepo's root checks `packages/x`. A config kept outside the
repository it describes names that repository's paths, so pass `--base-dir`:
`cigen validate --config ../trial/cigen.yml --base-dir .`. A relative `--config` is then read inside `--base-dir`. When
such a config's excludes remove nothing, `validate` warns that its files were looked up in its own folder and gives
that command (code `validate_base_dir`). `generate` takes the same `--base-dir`.

The top level is checked first, then each command, workflow and job on its own, so one broken job doesn't hide the
problems in the others, then `needs` and input groups across the jobs that loaded. From 0.2.1, each
job's modules are expanded for every provider, as `generate` would, so a config that validates generates; 0.2.0 checks
that each module loads, and a few module errors appear only at `generate`. Every unknown key is reported, each
with its own suggestion, so one run lists them all. A file that isn't valid YAML stops loading at that file.

```text
$ cigen validate
error: cigen.yml (at workflows.ci.jobs.build.stpes): unknown key `stpes`
  help: did you mean `steps`?
error: cigen.yml (at workflows.ci.jobs.test.requires): unknown key `requires`
  help: `requires` is now `needs`.

The config has 2 problems. `cigen validate --format json` lists them as data.
```

With `--format json`, it prints one object on stdout, for agents and scripts. `line` is set for YAML syntax errors, and
`suggestion` is `null` when there's nothing to suggest. `warnings` lists problems that don't stop the config generating,
each with a stable `code` ([warning codes](#warning-codes)) and its `message`; the text form prints them on stderr as
`warning: …`, and so does `cigen generate`:

```json
{
  "valid": false,
  "config": "cigen.yml",
  "errors": [
    {
      "code": "unknown_key",
      "file": "cigen.yml",
      "line": null,
      "path": ["workflows", "ci", "jobs", "test", "requires"],
      "message": "unknown key `requires`",
      "suggestion": "`requires` is now `needs`."
    }
  ],
  "warnings": []
}
```

`generate` and `hash --job` print config errors in the same text form. `code` says what kind of problem each one is
(see [Errors as JSON](#errors-as-json)).

## Errors as JSON

Every command that takes `--format json` (`validate`, `generate`, `explain`, `plan`, `replay`, `modules`, and `expand`
with `--format json`) prints a failure as JSON on stdout too, and exits 1. Logs (`-v`) go to stderr:

```json
{
  "errors": [
    {
      "code": "unknown_key",
      "file": "cigen.yml",
      "line": null,
      "path": ["workflows", "ci", "jobs", "test", "stpes"],
      "message": "unknown key `stpes`",
      "suggestion": "did you mean `steps`?"
    }
  ]
}
```

The fields are the ones `validate` prints. `validate --format json` keeps its own `{valid, config, errors, warnings}`
object. A
provider plugin's error has the code `provider_error`, the provider's own code in `provider_code`
(`GITHUB_GENERATE_ERROR`), and its fix hint as the suggestion. Any other failure (the file system, the network) is one
error with the code `error`, no file or path, and the whole message. A command line clap can't parse (an unknown
option, a missing argument) isn't JSON: it exits 2 with the usage error on stderr.

`code` is a stable name to match on: a code never changes meaning once released; new ones may be added.

| Code                         | What it means                                                                                                                                                                                                                                                                               |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `config_not_found`           | No config at the path given, or none in the project                                                                                                                                                                                                                                         |
| `config_shadowed`            | A config outside the project (`--base-dir`) where the project has its own config at the path the generated `cigen hash` steps read, so CI would hash with that one                                                                                                                          |
| `output_not_repository_root` | `generate --output` above the project that isn't the root of the repository it's in, where CI runs the generated steps                                                                                                                                                                      |
| `generated_file_owned`       | A file `generate` would write that another config in the same output directory wrote, by its `Source:` header: two configs with a workflow of the same name                                                                                                                                 |
| `both_layouts`               | Both a `cigen.yml` and a `.cigen/` directory                                                                                                                                                                                                                                                |
| `unreadable`                 | A config file or directory that can't be read                                                                                                                                                                                                                                               |
| `invalid_yaml`               | A file that isn't valid YAML                                                                                                                                                                                                                                                                |
| `starlark_error`             | A `.star` file that fails: a syntax or runtime error, `fail()`, a refused `load()` or `repo.*` path, a value that isn't config, or the tick budget used up                                                                                                                                  |
| `matrix_value_rewritten`     | A matrix value YAML would read as something other than what's written                                                                                                                                                                                                                       |
| `not_a_mapping`              | A file or key that must be a mapping and isn't                                                                                                                                                                                                                                              |
| `non_string_key`             | A key or name that isn't a string                                                                                                                                                                                                                                                           |
| `invalid_file_name`          | A file name that isn't valid UTF-8, or a config path a generated shell command can't name                                                                                                                                                                                                   |
| `defined_twice`              | The same key, or job id, defined in two places                                                                                                                                                                                                                                              |
| `missing_config_file`        | A `.cigen/` directory with no `config.yml`                                                                                                                                                                                                                                                  |
| `unknown_key`                | A key cigen doesn't know, usually with the key it may be                                                                                                                                                                                                                                    |
| `invalid_value`              | A value of the wrong type or form                                                                                                                                                                                                                                                           |
| `no_provider`                | No CI provider configured                                                                                                                                                                                                                                                                   |
| `unknown_provider`           | A provider cigen doesn't have                                                                                                                                                                                                                                                               |
| `reserved_name`              | A job id starting with `cigen_`, which cigen reserves for its own jobs                                                                                                                                                                                                                      |
| `unknown_job`                | A job that isn't defined                                                                                                                                                                                                                                                                    |
| `no_jobs`                    | The config defines no jobs                                                                                                                                                                                                                                                                  |
| `needs_itself`               | A job that needs itself                                                                                                                                                                                                                                                                     |
| `unknown_need`               | A job that needs a job that isn't defined, or a `github: { needs }` naming a job cigen adds (`cigen_gate_ci`)                                                                                                                                                                               |
| `needs_and_after`            | A job named in both a job's `needs` and its `after`                                                                                                                                                                                                                                         |
| `after_consumed`             | A job that takes something from a job in its `after`, or names `cigen_install` there                                                                                                                                                                                                        |
| `after_approval`             | A CircleCI approval upstream of a job's `after` job that the job doesn't need itself                                                                                                                                                                                                        |
| `matrix_and_strategy`        | A job with both a cigen `matrix:` and a GitHub `strategy`                                                                                                                                                                                                                                   |
| `invalid_condition`          | A workflow condition with no kind, or an empty expression                                                                                                                                                                                                                                   |
| `unsupported_condition`      | A workflow condition its provider can't evaluate                                                                                                                                                                                                                                            |
| `invalid_input`              | An `input_groups` entry or a job's input pattern that isn't valid                                                                                                                                                                                                                           |
| `unknown_input_group`        | A job input naming an `@group` that isn't defined                                                                                                                                                                                                                                           |
| `insecure_pass_store`        | A `pass_store` URL or S3 endpoint that can't carry the run's token or keys                                                                                                                                                                                                                  |
| `invalid_pass_store`         | A `pass_store` without exactly one of `url` and `s3`, or an `s3` setting that isn't valid                                                                                                                                                                                                   |
| `unused_pass_store`          | A `pass_store` no workflow uses                                                                                                                                                                                                                                                             |
| `no_planner`                 | `skip: planner` where there's no planner                                                                                                                                                                                                                                                    |
| `invalid_planner_runner`     | A `planner: { runs_on }` the planner can't run on (Windows, macOS, an expression, an image)                                                                                                                                                                                                 |
| `unused_planner`             | A `planner:` no workflow uses                                                                                                                                                                                                                                                               |
| `invalid_gate_name`          | A `planner: { gate_name }` that can't name the gate's check (at the top level, an expression, shared by two workflows, another job's name)                                                                                                                                                  |
| `unused_act`                 | An `act:` in a config that generates no GitHub Actions workflow                                                                                                                                                                                                                             |
| `invalid_workflow_runner`    | A workflow `runs_on` that names a container image, or that GitHub Actions doesn't run                                                                                                                                                                                                       |
| `invalid_runner_speedups`    | A `runner_speedups: { docker_ram_disk }` that isn't a `tmpfs` size (`8g`, `50%`), or is zero                                                                                                                                                                                                |
| `invalid_local_clone`        | A `local_clone:` that is `true`, isn't an absolute path, has a zero `timeout`, or is on a job checking out another `ref` or `repository`, or a `pull_request_target` workflow                                                                                                               |
| `invalid_triggers`           | A workflow `triggers:` with a bad pattern or cron, set with a GitHub `on:`, or on CircleCI                                                                                                                                                                                                  |
| `invalid_changed_from_main`  | A `changed_from_main:` on GitHub Actions, with `always_run`, on a job that has no inputs and needs no marked job, or a job that needs a marked job without the mark                                                                                                                         |
| `invalid_finished_wait`      | A job that waits whatever the result (`after_all: finished`) with `inputs`, `skip`, `changed_from_main` or `gates: true`, or one another job needs or waits for                                                                                                                             |
| `invalid_placement`          | A job's `placements:` or `when_placed:` that can't work: no top-level `placements:`, a provider other than CircleCI, a bad name, `steps` on a job with modules, a `needs` or `after` outside the workflow, a job with `matrix:` or `after_all`, or a `when_placed` placement no job defines |
| `unknown_module`             | A module that isn't in the registry                                                                                                                                                                                                                                                         |
| `unknown_module_parameter`   | A module parameter the module doesn't take                                                                                                                                                                                                                                                  |
| `invalid_module`             | A module whose parameters, project files or place in `modules:` are wrong                                                                                                                                                                                                                   |
| `module_placement`           | A `- modules:` step that can't place its modules                                                                                                                                                                                                                                            |
| `reusable_caller`            | A job that calls a reusable workflow and has a key only a job with steps can have                                                                                                                                                                                                           |
| `unknown_github_job_key`     | A key in a job's `github:` block that GitHub doesn't allow on a job with steps, so GitHub would refuse the workflow                                                                                                                                                                         |
| `boolean_github_key`         | A boolean key (`true:`) in a `github:` block: a YAML 1.1 tool such as PyYAML writes GitHub's `on:` that way. Write `on:`                                                                                                                                                                    |
| `workflow_too_large`         | A generated GitHub workflow file over the 512,000 bytes GitHub runs                                                                                                                                                                                                                         |
| `misplaced_always_run`       | `always_run` on a step, or on a job with no `inputs`, where it can't change anything                                                                                                                                                                                                        |
| `invalid_flag`               | A commit flag or `run_if_flag` that isn't valid (two flags with one `subject`, `run_if_flag: []`), or flags on GitHub Actions                                                                                                                                                               |
| `invalid_template`           | A [job template](/docs/jobs/#templates) or `extends:` that isn't valid                                                                                                                                                                                                                      |
| `invalid_artifacts`          | A job's [`artifacts`](/docs/jobs/) with `retention`, outside the checkout or in `.git`, a glob, beside a `pass_store` or on a matrix job, or an upload named `cigen-outputs-...`                                                                                                            |
| `refused_step`               | A step (or a job's key, such as a variable its `env:` sets) cigen can't read all of, under `strict_inputs`, with no `trust_inputs` to cover it ([inputs](/docs/inputs/#trusting-a-step))                                                                                                    |
| `invalid_when_skipped`       | A job's `when_skipped` that never runs or takes what the job makes: no `inputs`, no steps, `needs` read, a download                                                                                                                                                                         |
| `unknown_command`            | A step that calls a command no one defines (not under `commands:`, a CircleCI step or an orb's command)                                                                                                                                                                                     |
| `invalid_section_tag`        | A CircleCI section tag (`<<# parameters.x >>`) cigen can't read: unclosed, nested, holding a stray `<<`, around a parameter that isn't a boolean of the command, in a job's own steps, or reading a parameter with no default a call doesn't pass                                           |
| `unlisted_toolchain`         | A job's `toolchains`, from a template or its workflow, leaves out a toolchain one of its steps runs                                                                                                                                                                                         |
| `provider_error`             | A provider plugin's own error, with its code in `provider_code`                                                                                                                                                                                                                             |
| `error`                      | Any other failure                                                                                                                                                                                                                                                                           |

`module_placement` is for a `- modules:` step that parses but can't be placed. One that doesn't parse
(`- modules: node`, or `modules: all` beside another key) is an `invalid_value` at the job.

## Warning codes

A warning doesn't stop the config generating. Its `code` is stable in the same way as an error's.

| Code                                 | What it means                                                                                                                                                                                                                                                                                                                                                      |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `circleci_runs_on`                   | A workflow `runs_on` in a config that also generates for CircleCI, whose jobs run as if it weren't there                                                                                                                                                                                                                                                           |
| `circleci_step_halt`                 | A CircleCI `run` step whose command calls `circleci step halt` or `circleci-agent step halt`: the halt skips the step that marks the job passed, so `cigen_gate` fails. Only `validate` lists it                                                                                                                                                                   |
| `command_reads_job_env`              | A planned job's [command input](/docs/inputs/#command-inputs) that names a variable (`$NAME`, `${NAME}`) only the job's `env:`, `github:` `env:` or `circleci:` `environment:` sets: the plan runs the command without it. Only `validate` lists it                                                                                                                |
| `config_outside_base_dir`            | A config CI's checkout of the project won't have: outside the project (`--base-dir`), or linked from outside it, so the generated `cigen hash` steps won't find it                                                                                                                                                                                                 |
| `default_branch_unset`               | `cigen validate` only: the checkout's `origin/HEAD` names a default branch other than `main`, and the top-level [`default_branch`](/docs/configuration/#the-default-branch) isn't set                                                                                                                                                                              |
| `docker_restart_stops_services`      | A job with service containers (its own `services:`, the [services module](/docs/modules/)'s or its `github:` block's) that uses a step restarting Docker, which stops them for the rest of the job: `lockyer-labs/github-actions-hacks` without `docker: false`, or its `/docker` sub-action. Only `validate` lists it                                             |
| `flag_subject_overlap`               | A commit flag whose `subject` contains another flag's, so every commit that sets it sets the other too ([commit flags](/docs/configuration/#commit-flags))                                                                                                                                                                                                         |
| `input_matches_nothing`              | A job's include input that matches no file git tracks: a path, with a tracked file of the same name when there is one, or a glob whose fixed folder doesn't exist, so the job doesn't hash what it reads. Only `validate` lists it ([inputs](/docs/inputs/#inputs-that-match-nothing))                                                                             |
| `input_glob_matches_nothing`         | A job's include glob whose folder exists but that matches no file git tracks yet: it may be meant for files added later. `validate` lists it and `generate` prints it; `--strict` doesn't fail on it ([inputs](/docs/inputs/#inputs-that-match-nothing))                                                                                                           |
| `input_matches_more_ignoring_case`   | An input that matches some files only ignoring case (`Split/**` with `split/two.rs`), so the job doesn't hash them, though a Windows or macOS build reads them. Add an input in git's spelling, or rename the files ([inputs](/docs/inputs/#letter-case))                                                                                                          |
| `inputs_differ_only_in_case`         | Tracked files whose paths differ only in case, which a job's inputs match: a Windows or macOS checkout keeps only one of them, so the job may build a different file from the one hashed. Rename one ([inputs](/docs/inputs/#letter-case))                                                                                                                         |
| `job_never_skips`                    | A job that can never skip, with the reason `cigen explain` gives: a step in a directory cigen can't place, a need that always runs, or something in its hash cigen can't hash, such as a local action that uses its action path other than as a literal file, so its hash is used once ([skipping](/docs/skipping/#jobs-that-can-never-skip)). `validate` lists it |
| `job_without_inputs`                 | A job without `inputs` in a workflow whose other jobs skip, so it runs on every commit while they skip. Says to give it `inputs`, or `skip: false` if it runs every time on purpose ([jobs without inputs](/docs/skipping/#jobs-without-inputs)). `validate` lists it                                                                                              |
| `step_hashes_every_file`             | A step that makes its job hash every file in the project: a trusted or set-aside step that sources a script or runs `eval`, or that names the project's root. Names the job, the step and the reason, and counts the jobs that depend on it, which rerun with it. `generate` and `validate` list it                                                                |
| `mixed_os_matrix`                    | A job under `skip: planner` whose GitHub matrix runs on more than one OS and that cigen can't split into a job per entry, with the reason: the planner leaves it out, so every entry gets a runner on each push. Write it as a cigen `matrix:` ([skipping](/docs/skipping/#jobs-the-planner-leaves-out))                                                           |
| `needs_force_runs`                   | A job that always runs under the planner (or on CircleCI) and `needs` planned jobs it takes nothing cigen knows of from but their results, such as a required gate over `toJSON(needs)`, so they never skip: list them in its `after`, or require `cigen_gate`. Only `validate` lists it ([skipping](/docs/skipping/#jobs-that-make-planned-jobs-run))             |
| `nothing_planned`                    | A `skip: planner` workflow whose planner can plan none of its jobs, so every job runs every time; the message gives each job's reason ([checkout options](/docs/skipping/#checkout-options))                                                                                                                                                                       |
| `runner_speedups_docker`             | A job whose own `runner_speedups` asks for Docker (`docker: true`, `docker_ram_disk`) but gets no Docker restart: it has `services:`, a `container:` or a runner that isn't Linux, or `docker: false` ([runner speedups](/docs/runner-speedups/#where-it-runs))                                                                                                    |
| `step_set_aside`                     | A step (or a job's key) cigen can't read all of, set aside by `strict_inputs: false`: the job hashes its inputs and what cigen detects, and can skip. `--strict` doesn't fail on it ([inputs](/docs/inputs/#strict_inputs))                                                                                                                                        |
| `symlink_not_followed`               | `.github`, `.github/cigen`, `.github/workflows` or `.circleci` is a symlink, so `cigen generate` didn't look in it for files it no longer writes, and removed none there ([the files cigen owns](#the-files-cigen-owns))                                                                                                                                           |
| `untrusted_checkout`                 | A workflow that keeps passes in the GitHub Actions cache checks out a pull request's code on a trigger that runs untrusted code (`pull_request_target`, `issue_comment`, `workflow_run`), which could save a pass the default branch trusts ([skipping](/docs/skipping/))                                                                                          |
| `template_exclude_removes_job_input` | A template's input exclude that removes a file the job's own include names, so the job doesn't hash it; the message names the template, the exclude and one file. Only `validate` lists it ([templates](/docs/jobs/#templates))                                                                                                                                    |
| `trust_inputs_unneeded`              | A `trust_inputs` on a step cigen reads all of, or a job's `trust_inputs` naming a key cigen doesn't refuse or the job doesn't set: remove it ([inputs](/docs/inputs/#trusting-a-step))                                                                                                                                                                             |
| `unused_template`                    | A [job template](/docs/jobs/#templates) no job `extends`                                                                                                                                                                                                                                                                                                           |
| `workflow_size`                      | A GitHub workflow over 90% of the 512,000 bytes GitHub allows a workflow file ([skipping](/docs/skipping/#installing-cigen-on-the-runner))                                                                                                                                                                                                                         |

## `cigen generate`

Loads the config, checks it, and writes the generated files.

```sh
cigen generate                      # finds cigen.yml or .cigen/ in the current directory
cigen generate --config .cigen      # a .cigen/ directory
cigen generate --config ci/cigen.yml --output build/ci
cigen generate --check              # write nothing; fail if a generated file is out of date
cigen generate --check --fast       # the same check for a commit hook, without the warnings
```

| Option                  | What it does                                                                                                |
| ----------------------- | ----------------------------------------------------------------------------------------------------------- |
| `-c`, `--config <path>` | The config: a `cigen.yml` file or a `.cigen/` directory. Default: whichever `--base-dir` (or `.`) has.      |
| `-o`, `--output <dir>`  | Where to write the files. Default: `--base-dir`, else the directory that holds the config.                  |
| `--base-dir <dir>`      | The project the config is for, where its files are looked up. Default: the directory that holds the config. |
| `--format <format>`     | `text` (the default) or `json`.                                                                             |
| `--check`               | Write nothing. Fail when a generated file is out of date, with a diff and the command that fixes it.        |
| `--fast`                | With `--check`: leave out the warnings and the check of each step cigen refuses. See below.                 |

The project is the directory that holds the config, so `cigen generate --config packages/x/.cigen` run from a
monorepo's root generates for `packages/x`. A config kept outside the repository it describes generates for that
repository with `--base-dir`: `cigen generate --config ../trial/cigen.yml --base-dir .` checks
the modules here and writes here. A relative `--config` is then read inside `--base-dir`, and a config inside it
(`--config ci/cigen.yml --base-dir .`) is named by its path from there in the generated `cigen hash` steps. The hash
steps run in CI's checkout, which has no config from outside the repository, so `generate` warns until it's copied in
(code `config_outside_base_dir`), and warns the same about a config in the repository that links outside it. When the
repository has a config of its own where the hash steps would look (an outside `cigen.yml` in a repository with a
`cigen.yml` or `.cigen/`), CI would hash with that one and its inputs, so `generate` refuses (code `config_shadowed`):
move the config in, or give it a name the repository doesn't use. Each generated file's `# Regenerate with:` line runs
from the project root, with `--base-dir .` for a config in one of its folders. An `--output` above the project must
be the root of the repository it's in, where CI runs the generated steps: `--output packages` for `packages/x`, or one
above the repository, is refused, naming the root to use (code `output_not_repository_root`). `validate` takes the same
flag with the same default, and refuses and warns as `generate` does.

A step cigen can't read all of, with no `trust_inputs` and under `strict_inputs` (the default), stops `generate` with
an error (code `refused_step`) that names the job and the step and says where the fix goes; with `strict_inputs: false`
it's a warning (`step_set_aside`). See [trusting a step](/docs/inputs/#trusting-a-step). `generate` also prints a note
for each job that runs every time by design, with its reason, so none does so without saying why:

```text
note: job `audit` runs every time: it has no `inputs`
note: job `deploy` runs every time: it sets `always_run`
```

Generated files are deterministic: the same config always gives the same bytes. Commit them, and check in CI that
generating again changes nothing: `cigen generate --check` does that.

`cigen generate --check --fast` is for a commit hook. It renders the same files and fails the
same way when one is out of date. It leaves out two things that never change the generated files: the warnings, and
the check of each step cigen refuses under `strict_inputs`. Its output says so, and with `--format json` it lists them
as `"unchecked": ["warnings", "refused_steps"]`. Run `cigen validate` or the full `--check` in CI for both.

### The files cigen owns

> 0.2.2 and earlier leave a file they no longer write in place.

Every generated GitHub workflow and CircleCI config starts with a header that names the config it came from, by its
path from the output directory: `.cigen` for a config in the directory cigen writes to, `app/.cigen` for one below
it, `../shared/.cigen` for one outside it. Both are resolved through symlinks first, as the operating system resolves
them (`ln/..` is the parent of where `ln` points), so a directory reached two ways gives one name, and a `.cigen`
that is a symlink to a config elsewhere is named by where that config is.

```yaml
# generated: .github/workflows/ci.yml
# DO NOT EDIT - This file is generated by cigen
# Source: .cigen
# Regenerate with: cigen generate
#
```

cigen owns:

- a file in `.github/workflows/` (`.yml` or `.yaml`, not in a subdirectory), `.circleci/config.yml`,
  `.circleci/main.yml`, `.circleci/ungated.yml` or `.circleci/graph.yml` that starts with that header, when the header names this config (a
  leading `./` and trailing spaces aside);
- a file in `.github/cigen/`, where cigen writes the scripts its GitHub workflows share, that carries the line
  ``# Generated by cigen: `cigen generate` rewrites it, so don't edit it.`` first, or after its `#!` line.

When the config stops generating a file it owns (a workflow you renamed or removed), `cigen generate` removes it and
says so:

```text
  ✗ .github/workflows/old.yml (removed: cigen no longer writes it)
```

Renaming a workflow by case alone (`CI` to `ci`) removes the old file on a case-sensitive filesystem. Where the two
names are one file (macOS, Windows), cigen writes it and removes nothing.

A file without cigen's mark, such as a workflow you wrote by hand, is never removed or flagged. Keep your own files out
of `.github/cigen/` all the same: it's cigen's. With `--format json`, the files it removed are listed in `removed`.

Several configs can generate into one directory (`cigen generate --config app/.cigen --output .`, since GitHub reads
only the repository's root `.github/workflows/`). Each header names its own config (`# Source: app/.cigen`), so each
config removes only its own workflows, wherever the configs are. A shared script stays while another config's workflow
is there, since that config may still run it.

Two configs that generate a workflow of the same name into one directory would overwrite each other's file, so
`generate` refuses: `.github/workflows/ci.yml` was generated from `.cigen`, and `app/.cigen`
would overwrite it (code `generated_file_owned`). Rename the workflow in one of them, or generate one into another
directory. `generate --check` refuses the same way. A file whose header names a config that's no longer there, because
you moved or renamed it, is taken over by the config generating it now.

CI runs the generated steps from the output directory, its checkout's root. When that's above the project, every
generated `cigen hash`, `cigen plan` and `cigen flags` names the project with `--base-dir` (`--base-dir app`), so each
job hashes its own config's inputs, and the header's `# Regenerate with:` line runs from the output directory. An
output directory that isn't above the project is a folder to look at: its files name the project as their own folder,
so they run once copied to the project.

cigen never follows a symlink to look for files to remove. When `.github`, `.github/cigen`, `.github/workflows` or
`.circleci` is a symlink, it removes nothing there and gives the warning `symlink_not_followed`; a symlinked file is
never removed either.

### Checking the files

`cigen generate --check` renders the files as `generate` would and compares them with the ones on disk, without
writing anything. It exits 1 when any is stale: a file that differs (it prints a unified diff from the file on disk to
what cigen would write), a file cigen writes that isn't there, or an orphan, a file cigen owns and no longer writes. A
file checked out with CRLF line endings matches its LF original.

```text
$ cigen generate --check
cigen generate --check: 2 generated file(s) are out of date:

--- .github/workflows/ci.yml (on disk)
+++ .github/workflows/ci.yml (generated)
@@ -12,7 +12,7 @@
…
orphan: .github/workflows/old.yml (cigen wrote it, and no longer does: `cigen generate` removes it)

Run `cigen generate` and commit the result.
```

The command at the end repeats the `--config` and `--output` the check was given. With `--format json`, it prints:

```json
{
  "fresh": false,
  "stale": [
    {
      "path": ".github/workflows/ci.yml",
      "kind": "changed",
      "diff": "--- .github/workflows/ci.yml (on disk)\n…"
    },
    { "path": ".github/workflows/old.yml", "kind": "orphan" }
  ],
  "fix": "cigen generate",
  "warnings": []
}
```

`kind` is `changed`, `missing` or `orphan`, and only a changed file has a `diff`. When every file is up to date,
`fresh` is `true`, `stale` is empty and `fix` is `null`.

Errors name the file and key and say what to change. A directory with both `cigen.yml` and a `.cigen/` that holds config
is an error.

With `--format json`, it prints no progress lines, and on success one object on stdout: the files it wrote and its
warnings, each with a stable [code](#warning-codes); a GitHub workflow over the 512,000 bytes GitHub allows a
workflow file fails generation. Providers report errors only. A failure prints [errors as JSON](#errors-as-json).

```json
{
  "files": [".github/workflows/ci.yml"],
  "removed": [],
  "warnings": []
}
```

## `cigen hash`

Prints a hash: of one job, or of the files some patterns match.

```sh
cigen hash --job test
cigen hash --pattern 'src/**/*.rs' --pattern Cargo.lock
```

| Option                               | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--job <id>`                         | Hash a job, by its id in the config (`build/test`): its inputs, its definition and its [derived inputs](/docs/inputs/#derived-inputs).                                                                                                                                                                                                                                                                                                                                                                               |
| `-p`, `--pattern <glob>`             | Hash the files these globs match, with the same [rules as inputs](/docs/inputs/). Repeat it for more globs. Used when there's no `--job`.                                                                                                                                                                                                                                                                                                                                                                            |
| `--config <path>`                    | The config for `--job`. Default: the one in `--base-dir`. Elsewhere, its modules are checked against `--base-dir`.                                                                                                                                                                                                                                                                                                                                                                                                   |
| `--base-dir <dir>`                   | The project root that globs are relative to. Default `.`.                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `--output <name>`                    | Also write `name=<hash>` to `$GITHUB_OUTPUT`, when that's set.                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `--cache <file>`                     | Keep per-file hashes in this file, keyed by size, modification and change time and inode, to hash faster next time. A file changed within a second of the run (by the earlier of the cache's and the checkout's filesystem clocks) isn't kept, so it's hashed again next time.                                                                                                                                                                                                                                       |
| `--matrix <json>`                    | The job's matrix entry: for a job that runs GitHub's own matrix (`${{ toJSON(matrix) }}`), or for one instance of a cigen `matrix:` job, which is then hashed as that instance. Each entry gets its own hash.                                                                                                                                                                                                                                                                                                        |
| `--pipeline-value <name>=<value>`    | A CircleCI pipeline value as CircleCI filled it in (`pipeline.parameters.suite=quick`). The first `=` ends the name, and the rest is the value, whatever it holds. Repeat it for more values.                                                                                                                                                                                                                                                                                                                        |
| `--uses-pipeline-value <job>=<name>` | A job, by config id, that uses a pipeline value. The value goes into that job's hash, and so into the hash of every job that needs it. A value a job uses that no `--pipeline-value` gives is an error.                                                                                                                                                                                                                                                                                                              |
| `--runs-on <job>=<value>`            | GitHub: what a job's `runs-on` resolved to in this run (`${{ toJSON(<expression>) }}`), for a job that states `runner_platform`, by config id, or by generated name for an instance of a cigen `matrix:` job. It goes into that job's hash, and so into the hash of every job that needs it.                                                                                                                                                                                                                         |
| `--pipeline-contexts-env`            | CircleCI: the contexts with `when:` the setup job's plan chose, read from `CIGEN_PIPELINE_CONTEXTS`, which it writes into the job's environment (unreleased, on main). They go into the hash of each job whose contexts depend on the pipeline, and of every job that needs one. Without the variable, the command fails, so a job the plan didn't fill in records no pass.                                                                                                                                          |
| `--expect <hash>`                    | The hash a planner computed for the job. If the job's hash differs, it prints a warning annotation, naming the reason when it knows one (and why the planner didn't plan the job) (an image tag that moved, a Rust channel the job resolved itself), and still prints its own. For a job the planner didn't plan (an `unplanned-…` value) it prints a notice with the planner's reason instead (it couldn't hash the job, the config didn't load, or the planner ran off Linux or in a workspace that ignores case). |
| `--node-releases <json>`             | The Node releases a planner resolved the job's Node versions to (`{"22": "v22.12.0"}`). The job hashes those rather than a release published since. With `--output`, each resolved release is written as `node_release_<digest>` for `setup-node`.                                                                                                                                                                                                                                                                   |
| `--rust-channels <json>`             | The manifests a planner resolved the job's floating Rust channels to, as channel → sha256 (`{"stable": "3f…"}`); also read from `CIGEN_RUST_CHANNELS`. The job hashes those without fetching them. A channel it doesn't name, or a value that isn't 64 hex digits, the job resolves itself, with a warning.                                                                                                                                                                                                          |
| `--export-env github\|bash`          | Give the job's later steps each of its [command inputs](/docs/inputs/#command-inputs) with `name:` as that environment variable, holding the output its hash covers less one trailing newline (empty when the command failed): appended to `$GITHUB_ENV`, or exported in `$BASH_ENV` (CircleCI). The job also reads its plan's outputs from `CIGEN_COMMAND_OUTPUTS`.                                                                                                                                                 |
| `--toolchains <file>`                | Write the sha256 each of the job's own floating Rust channels hashed to this JSON file, with the job's hash, for `cigen check-toolchains` to check before the job records its pass.                                                                                                                                                                                                                                                                                                                                  |

Patterns that match no files hash to the word `empty`, unless one matches files in another case that the other
patterns don't match, which is an error naming git's spelling (see [inputs](/docs/inputs/)).

A CircleCI pipeline value (`<< pipeline.parameters.suite >>`) is filled in when CircleCI compiles the config, so a job
that uses one runs differently with each value while its files stay the same. `--pipeline-value` and
`--uses-pipeline-value` put the value into the hash of each job that uses it: the same value gives the same hash, and an
empty value is a value, unlike none at all. A use naming a job the config doesn't have is an error: name a job by its
config id. The generated CircleCI config passes them in each hash step and in the setup job's `cigen plan`
([Skipping](/docs/skipping/)).

A job that uses a floating Rust channel (`stable`, `nightly`, `1.80`) fetches what the channel points to now from
`static.rust-lang.org` and hashes that, and one whose `node` module has a loose version on GitHub (`22`, `lts/*`, an
`engines.node` range) hashes the newest release in `nodejs.org/dist/index.json` that the version takes in, so a new
release changes the hash. If the fetch fails, it warns and the hash is one no other run gets, so the job runs. A
planned job hashes the Rust manifests its plan resolved (`--rust-channels`) and fetches none. See
[floating toolchains](/docs/skipping/#floating-toolchains).

A job with a [command input](/docs/inputs/#command-inputs) runs the command and hashes the
SHA-256 of what it printed, or, under the planner, hashes what its plan's run printed (`CIGEN_COMMAND_OUTPUTS`). A
command that fails gives a hash no other run gets, so the job runs. `cigen explain` runs it the same way.

## `cigen explain`

Shows what a job's hash covers: each declared input with the files it matches, the inputs cigen derived from the job,
and the hash. For a job that `extends` [templates](/docs/jobs/#templates), it also lists each setting they touched,
where its value came from, and the value it replaced
(`env.HEADLESS = "0" (the job, replacing "1" from template system)`; `templates` in JSON). Use it to see why a job ran
or skipped, or to check that a new job's `inputs` match the files you meant.

```sh
cigen explain test
cigen explain test --format json   # the same, as data
```

| Option                                      | What it does                                                                                           |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `<job>`                                     | The job's id.                                                                                          |
| `-c`, `--config <path>`                     | The config. Default: the one in `--base-dir`. Elsewhere, its modules are checked against `--base-dir`. |
| `--base-dir <dir>`                          | The project root, where input patterns and step paths are looked up. Default `.`.                      |
| `--format <format>`                         | `text` (the default) or `json`.                                                                        |
| `--matrix <json>`                           | For a job that runs GitHub's own matrix: one entry, to show that entry's hash.                         |
| `--pipeline-value`, `--uses-pipeline-value` | As for `cigen hash`: the pipeline values each job uses, shown under "Also hashed".                     |
| `--runs-on`                                 | As for `cigen hash`: what a job's runner resolved to, shown under "Also hashed".                       |

For this config:

```yaml
# cigen.yml
provider: github
input_groups:
  rust:
    - 'src/**/*.rs'
    - Cargo.toml
    - Cargo.lock
workflows:
  ci:
    jobs:
      test:
        image: rust:1.85
        inputs:
          - '@rust'
          - scripts/test.sh
        steps:
          - run: ./scripts/test.sh
```

```text
$ cigen explain test
Job `test` in workflow `ci`

Declared inputs:
  @rust
    Cargo.lock (1 file)
      Cargo.lock
    Cargo.toml (1 file)
      Cargo.toml
    src/**/*.rs (1 file)
      src/main.rs
  scripts/test.sh (1 file)
    scripts/test.sh

Derived inputs:
  Cargo.lock (lockfile)
  rust-toolchain (toolchain pin)
  scripts/test.sh (named in a step)
  **/package.json (every package.json, no files)

Also hashed:
  cigen 0.2.0
  the job's definition (workflows.ci.jobs.test)
  the settings of workflow `ci`
  the actions cigen writes for it: `actions/checkout` v7.0.1

Hash: 14142dcec65e19205b7e312f791c519ad6bfde6b61210489c41bcc56d9aa9cd7
```

A declared pattern that matches no files shows `(no files)`, which usually means a typo. Derived inputs are the files
cigen adds on its own (see [derived inputs](/docs/inputs/#derived-inputs)); commands and services the job uses are
listed by their config path, and patterns cigen adds (every `package.json`, and the files a job's modules contribute)
say which. A job that `needs` others lists them under `Needs` with their own hashes, which are part of its hash, so a
change upstream makes it run too. The hash is the one `cigen hash --job test` prints, and the one the generated workflow
looks up while it's up to date with the config. A job that runs GitHub's own matrix hashes each entry in, so each entry
has its own hash: explain says so, and `--matrix '{"rust": "nightly"}'` shows one entry's hash. A job with steps or
keys cigen refuses (see [trusting a step](/docs/inputs/#trusting-a-step)) lists each under `Trusted steps`
(`trust_inputs`, with its reason), `Steps set aside` (`strict_inputs: false`) or `Refused` (neither: the job runs every
time), with a `refused:` line for each thing cigen couldn't read in it. In JSON they're
`derived.refusals`, each with `origin` (`at`, its key path in the config; `label`, how messages name it; `fix`, what
can trust it: `step`, `{"job_key": "env.HOME"}` or `nothing`; and `trusted`, the reason, when it's trusted), `why` and
`handling` (`trusted`, `refused` or `set_aside`).

With `--format json`, it prints one object with `job`, `workflow`, `inputs` (each `entry` with its `patterns` and their
`files`), `derived` (`config` paths, and `files` and `patterns`, each with a `reason`), `needs` (each `job` with its
`hash`), `also_hashed`, `runs_matrix`, `matrix_entry` (the entry given, or `null`) and `hash`. An unknown job is an
error that suggests the closest id.

## `cigen unclaimed`

Lists the files git tracks that no job's hash reads: a file a job uses but doesn't list as an input is a false skip
waiting to happen, since changing it doesn't rerun the job. Add each file a job uses to its `inputs`, and list the rest
under [`unclaimed`](/docs/inputs/#unclaimed-files).

```sh
cigen unclaimed
cigen unclaimed --format json   # the same, as data
cigen unclaimed --check         # exit 1 if any file is unclaimed, for CI
```

| Option                  | What it does                                                                          |
| ----------------------- | ------------------------------------------------------------------------------------- |
| `-c`, `--config <path>` | The config. Default: the one in `--base-dir`.                                         |
| `--base-dir <dir>`      | The project root, whose tracked files are listed. Default `.`.                        |
| `--format <format>`     | `text` (the default) or `json`.                                                       |
| `--check`               | Exit 1 when any file is unclaimed. Without it, the command exits 0 whatever it finds. |

A file is claimed when a job's hash reads it, exactly as [`cigen explain`](#cigen-explain) lists them: its declared
inputs, and the toolchain pins, lockfiles, module files and files named in its steps that cigen derives. Each instance
of a [`matrix:`](/docs/jobs/#matrix) job counts, since each can have its own inputs. The config's own files (the
`cigen.yml`, or everything in `.cigen/`) are counted apart: they reach each hash through the job's definition. Floating
toolchains aren't resolved, so it needs no network, and nothing it does changes a hash. Untracked files aren't listed.

```text
$ cigen unclaimed
2 of 40 tracked files are unclaimed: no job's hash reads them (31 read by a job's hash, 5 in the config, 2 under `unclaimed`).
  docs/guide.md
  scripts/release.sh

Add each file a job uses to its `inputs`, and list the rest under `unclaimed`.
```

An `unclaimed` glob that matches no tracked file is named, since it may be stale. With `--format json`, it prints one
object with `files` (the unclaimed files, sorted), the counts `tracked`, `claimed`, `config` and `ignored`, and
`unused_patterns`.

## `cigen expand`

Prints the whole config as one `cigen.yml`, the way the loader sees it: a `.cigen/` directory's files merged into one
document. Use it to read a split config in one place, to turn a `.cigen/` directory into a single `cigen.yml`, or to
hand an agent the whole config at once.

```sh
cigen expand                        # finds cigen.yml or .cigen/ in the current directory
cigen expand --config .cigen > cigen.yml
cigen expand --format json
```

| Option                  | What it does                                                                                           |
| ----------------------- | ------------------------------------------------------------------------------------------------------ |
| `-c`, `--config <path>` | The config: a `cigen.yml` file or a `.cigen/` directory. Default: whichever the current directory has. |
| `--format <format>`     | `yaml` (the default) or `json`.                                                                        |

For a `.cigen/` directory with `config.yml`, `commands/setup.yml`, `workflows/ci.yml` and
`workflows/ci/jobs/test.yml`:

```text
$ cigen expand
provider: github
input_groups:
  rust:
  - src/**/*.rs
  - Cargo.lock
commands:
  setup:
    steps:
    - run: cargo fetch
workflows:
  ci:
    jobs:
      test:
        image: rust:1.85
        inputs:
        - '@rust'
        steps:
        - setup
        - run: cargo test
    github:
      on:
      - push
```

The YAML loads to the same config as the directory, but comments aren't kept. Commands
stay as references (`- setup`): expanding them into steps is the provider's job. The config is checked first, so a
config with problems prints the same errors as `cigen validate` and nothing on stdout.

## `cigen modules`

From 0.2.1. Lists the [modules](/docs/modules/) a job can name under `modules:`, or shows one:
its parameters with their defaults and meanings, then its README. It reads the registry the module docs are generated
from, so it always matches the cigen you run, and needs no config.

```sh
cigen modules list
cigen modules show rust
cigen modules list --format json   # {modules: [{name, summary, family, providers, requires, parameters}]}
cigen modules show node --format json   # the same fields for one module, plus readme
```

```text
$ cigen modules list
kache: Caches the job's Rust compiles with kache, saved only on one branch, so a cold or broken cache only costs time.
  family: none; providers: circleci, github; needs first: rust
  parameters: version, save_branch
…
```

Each parameter has a `name`, a `default` and a `meaning`, as the module's README documents it. `family` is the
toolchain whose pins and lockfiles the module adds to a job's inputs (`null` for none), and `requires` lists the
modules a job must name before this one. The files a module adds to a job's hash depend on its parameters and the
project: `cigen explain <job>` shows them. An unknown name is an error that suggests the closest module.

| Option              | What it does      |
| ------------------- | ----------------- |
| `--format <format>` | `text` or `json`. |

## `cigen plan`

Run with no options, `cigen plan` shows on your machine what the GitHub planner would do with each job. With the
options below, it runs the steps of a planner in CI.

### Locally

From 0.2.1. `cigen plan` reads the config, works out the jobs the GitHub provider would
generate, and prints, workflow by workflow, each job with its hash and what the planner does with it. Each job comes
after the jobs it needs. It changes nothing and reads no pass store: the GitHub Actions cache can't be read from your
machine. So a job that the planner looks up is shown with its key and the conditions it runs under, never as skipped.

```sh
cigen plan
cigen plan --workflow ci --format json   # one workflow, as data
```

```text
Workflow `ci` (planned by `cigen_plan`)
  build: looks up cigen/1/0/build/9c1e…
    runs unless a pass is recorded under its key, and runs anyway if `test` runs (it needs this job)
  docs: looks up cigen/1/0/docs/41d0…
    runs unless a pass is recorded under its key
  notify: runs
    it has no inputs to check
  test: looks up cigen/1/0/test/b7a2…
    runs unless a pass is recorded under its key

The pass store isn't read locally: a job that looks up its key skips only if CI finds a pass there.
```

The jobs it plans, their hashes and their keys are the ones the generated `cigen_plan` job computes, from the same code;
`cigen explain <job>` shows what a hash covers. It plans only GitHub Actions workflows (a config without the `github`
provider is an error that says so), and takes no pipeline values, since GitHub Actions has none.

What the verdicts and reasons mean:

| Verdict          | Reason                                                                                                                                       | What it means                                                                                                                                                                                                 |
| ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `looks up <key>` | runs unless a pass is recorded under its key                                                                                                 | The planner looks the key up. A pass there skips the job; none runs it. Except that every job runs on a scheduled run, a re-run of all jobs, and a manual run with `cigen_force`.                             |
| `looks up <key>` | ... and runs anyway if `<job>` runs (it needs this job)                                                                                      | A job that needs it is planned too. If that job runs, this one runs as well, since a skipped job leaves no outputs or artifacts behind.                                                                       |
| `runs`           | `<job>` needs it and runs                                                                                                                    | A job that always runs needs it, directly or through other jobs, so it runs whatever the store holds.                                                                                                         |
| `runs`           | cigen can't hash it, so it runs: `<error>`                                                                                                   | Its hash failed (a missing file, a toolchain that can't be resolved). The planner gives it a key no pass is recorded under.                                                                                   |
| `runs`           | it has no inputs to check                                                                                                                    | It has no `inputs`, so nothing tells cigen whether it passed before.                                                                                                                                          |
| `runs`           | `` `<job>`, which it needs [through `<need>`], has no inputs, so it runs on every commit, and what this job uses can change on any commit `` | A job it needs, directly or through other jobs, has no `inputs`, so it runs on every commit and can hand this job something new each time. This job's own `inputs` can't see that, so it runs too.            |
| `runs`           | it has a step cigen can't read all of, ``step <n> `<name>` (at <path>): <why>``                                                              | A step runs a file cigen never sees, such as a script it downloads, so the job runs every time even under `strict_inputs: false`. The reason names the step and what cigen refused, as `cigen validate` does. |
| `runs`           | it builds the cigen the planner runs                                                                                                         | The [`cigen_install`](/docs/install/) job: the planner waits for it.                                                                                                                                          |
| `runs`           | it runs GitHub's own matrix, so each entry checks its own pass                                                                               | A job with a GitHub `strategy.matrix` isn't planned; each entry looks itself up once it starts.                                                                                                               |
| `runs`           | its checkout options differ from the planner's                                                                                               | The planner hashes the project as its own checkout sees it, so a job checked out differently isn't planned.                                                                                                   |
| `runs <key>`     | `` `skip: in_job` ``: it starts, then skips its steps if a pass is recorded under its key                                                    | A [`skip: in_job`](/docs/skipping/) job gets a runner, then looks itself up. `<runner.os>` in the key is the runner's OS, filled in on the runner.                                                            |
| `runs`           | the workflow runs only on `schedule`, and a scheduled run runs every job                                                                     | The workflow's `on:` names only `schedule`, and a scheduled run never skips, in the planner or in the job.                                                                                                    |
| `decides itself` | its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs                                                   | The planner leaves it and its `if` alone, and it doesn't make the jobs it needs run.                                                                                                                          |

A workflow with no job to plan has no planner, and says so. The jobs cigen adds (`cigen_plan`, `cigen_gate`) aren't
listed. A job with GitHub's own matrix shows no hash: each entry hashes with its entry.

CI hashes the committed files of a git checkout, so `cigen plan` warns when its keys may not be CI's: outside a git
repository, and when tracked files differ from the last commit (edited, deleted or staged; untracked files aren't
inputs). A job whose input you deleted can't hash locally and shows as running, though CI, hashing the commit, may
still skip it. Commit to see CI's keys. The flags only a CI planner reads (`--hit`, `--github-job`, `--event` and the
rest) are errors without `--github-hashes` or `--github-decide`, and `--workflow` and `--format` are errors with them.

| Option              | What it does                                                                                                                  |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `--workflow <name>` | Plan only this workflow.                                                                                                      |
| `--format json`     | Print `{workflows: [{name, planner, jobs: [{id, config_id, planned, matrix, hash, key, verdict, runs_if, reason, needs}]}]}`. |
| `--config <path>`   | The config. Default: the one in `--base-dir`.                                                                                 |
| `--base-dir <dir>`  | The project root that inputs are relative to. Default `.`.                                                                    |

### On CircleCI

The two halves of a CircleCI setup job that skips jobs which already passed. From 0.2.1, the
CircleCI provider's setup job calls both (see [skipping on CircleCI](/docs/skipping/#on-circleci)), and `--job` takes
`<name>:<id>`; in 0.2.0 no generated job calls it, and `--job` takes the config id.

```sh
cigen plan --hash-dir /tmp/cigen/hashes --job build --job test=4f1c2a9e0b7d3e65
cigen plan --circleci-continue .circleci/main.yml --passed /tmp/cigen/passed --hash-dir /tmp/cigen/hashes \
  --output .circleci/planned.yml
```

With `--hash-dir` and `--job`, it writes each job's hash to `<dir>/<name>`, with no newline, as the job's own step
writes it (`printf '%s'`), so the two files have the same checksum. `<name>` is the name the job runs as. When its id in
the config differs (a job in `jobs/build/compile.yml` runs as `compile`), give both, as `compile:build/compile`: the
hash is the config id's. Add `=<digest>` when the job's hash step passes `--modules-digest <digest>`. A job it can't
hash, or a config that doesn't load, gets a one-off value that no pass is recorded under, so the job runs; an id that
would leave the directory gets no file, and its job runs. For one instance of a cigen `matrix:` job, add
`--matrix <name>=<entry>` with the entry as JSON, as its hash step passes it to `cigen hash --matrix`
(`--job build-linux:build --matrix 'build-linux={"os":"linux"}'`), so each instance gets its own hash. A job that runs
GitHub's own matrix hashes each entry with `cigen hash --matrix` instead. Pipeline values go in with `--pipeline-value`
and `--uses-pipeline-value`, as for `cigen hash`.

With `--circleci-continue`, it writes the config to continue the pipeline with, without each job that has a file in
the `--passed` directory. With `--hash-dir` too, a pass counts only if its file holds the job's hash from that
directory. A passed job stays when a job that requires it runs, since that job may need what it produces. Two kinds of
edge let it go anyway. One is an edge to a job in that job's [`after`](/docs/jobs/#after), given as
`--after <job>=<after>`. The other is an edge to a need whose `artifacts:` that job restores, given as
`--restores <job>=<need>`. An approval job goes when everything waiting on it does. The gate (`cigen_gate`, or `cigen_gate_<workflow>`) always stays,
requiring only the jobs that remain, and the jobs it checks (`CIGEN_GATE_JOBS` in its `environment`) shrink to match.
The planned config is JSON, which CircleCI reads as YAML: every string stays quoted, so `"yes"` or `"1:20"` keeps its
meaning.

It writes the config unchanged, so every job runs, when it can't plan it: a workflow entry with `matrix`, one name for
different jobs in two workflows, a planned `requires` that would name a job no longer in its workflow, or an unquoted
value that CircleCI's YAML 1.1 reads differently from YAML 1.2 (`no`, `on`, `1_000`, `1:20`, `0755`, `2026-12-04`, a
bare `=` or `<<` value). A gate is a job named `cigen_gate` or `cigen_gate_<workflow>` with `CIGEN_GATE_JOBS` in its
`environment`. With `--hash-dir`, a job that runs a matrix and gets no `--matrix` gets a warning: its hash is the job's,
which no entry's pass matches.

| Option                                           | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--hash-dir <dir>`                               | Write the hashes of the `--job`s here, or, with `--circleci-continue`, check passes against them.                                                                                                                                                                                                                                                                                                                                                  |
| `--job <name>[:<id>][=<digest>]`                 | A job to hash, by the name it runs as and its config id. Repeat it for more jobs.                                                                                                                                                                                                                                                                                                                                                                  |
| `--matrix <name>=<entry>`                        | The matrix entry (JSON) of the cigen `matrix:` instance that `--job <name>` hashes.                                                                                                                                                                                                                                                                                                                                                                |
| `--pipeline-value`, `--uses-pipeline-value`      | As for `cigen hash`, for every `--job`: a job that uses a value no `--pipeline-value` gives can't be hashed, so it runs, and so does every job that needs it. An error with `--github-hashes`, since GitHub Actions has no pipeline values.                                                                                                                                                                                                        |
| `--config <path>`                                | The config. Default: the one in `--base-dir`.                                                                                                                                                                                                                                                                                                                                                                                                      |
| `--base-dir <dir>`                               | The project root that inputs are relative to. Default `.`.                                                                                                                                                                                                                                                                                                                                                                                         |
| `--circleci-continue <file>`                     | The CircleCI config to continue with.                                                                                                                                                                                                                                                                                                                                                                                                              |
| `--passed <dir>`                                 | A directory holding a file named after each job whose pass was found.                                                                                                                                                                                                                                                                                                                                                                              |
| `--after <job>=<after>`                          | A `requires` edge to a job in the job's `after`: that job may go while the job runs.                                                                                                                                                                                                                                                                                                                                                               |
| `--restores <job>=<need>`                        | A `requires` edge to a need whose `artifacts:` the job restores: that need may go while the job runs.                                                                                                                                                                                                                                                                                                                                              |
| `--flags-dir <dir>`                              | What `cigen flags` wrote: the jobs its `off` lists, which wait for a commit flag that isn't set, are left out too. It refuses (exits non-zero, writing nothing) a directory whose `off` or `gated` it can't read whole, or an `off` naming a job `gated` doesn't list. With any gated job, a plan that fails exits non-zero and writes nothing, rather than continue with every job. Without it, a config with `ungated.yml` beside it is refused. |
| `--write-contexts <file>`                        | CircleCI: write which of the jobs' contexts with `when:` this pipeline attaches (unreleased, on main). `--branch`, `--tag`, `--schedule` and `--manual` describe the pipeline, as for `cigen flags`. The setup job's "Choose contexts" step runs it.                                                                                                                                                                                               |
| `--contexts <file>`                              | What `--write-contexts` wrote. With `--hash-dir`, each job's hash takes the contexts it was given. With `--circleci-continue`, the plan removes the rest from each job's entry and writes them into the environment of every job whose hash takes them (`CIGEN_PIPELINE_CONTEXTS`). A file it can't read fails the plan.                                                                                                                           |
| `--circleci-place <file>`                        | With `--place-command`: run the command and write the jobs it places under one of their `--form`s to the file, one `<job>=<placement>` a line. A command that fails, or runs for more than five minutes, places nothing. See [placements](/docs/configuration/#placements).                                                                                                                                                                        |
| `--place-command <command>`                      | The command `--circleci-place` runs, with `sh -c`.                                                                                                                                                                                                                                                                                                                                                                                                 |
| `--placements <file>`                            | What `--circleci-place` wrote: with `--hash-dir`, each placed job is hashed as its form; with `--circleci-continue`, its form runs in its place.                                                                                                                                                                                                                                                                                                   |
| `--form <job>=<placement>[@<digest>]:<requires>` | A job's form under a placement, with its definition digest and the jobs it requires, comma-separated.                                                                                                                                                                                                                                                                                                                                              |
| `--when-placed <job>=<placement>,...`            | With `--circleci-continue`: a job that runs only when a job was placed under one of these placements, and is left out otherwise.                                                                                                                                                                                                                                                                                                                   |
| `--graph <file>`                                 | With `--circleci-continue`: the job graph the CircleCI provider generates beside the config (`.circleci/graph.yml`), with its `after`, `restores`, `forms` and `when_placed` lists, each as the flag of the same name takes it. The setup job's plan reads it in place of those flags.                                                                                                                                                             |
| `--graph-sha256 <hex>`                           | With `--graph`: the SHA-256 the file must have after cigen's header. The setup job's plan and hash commands pass it, so a graph that isn't the one the config was generated with (a commit that skipped regenerating it, or edited it) fails the plan, and every job runs.                                                                                                                                                                         |
| `--output <file>`                                | Where to write the planned config.                                                                                                                                                                                                                                                                                                                                                                                                                 |

### On GitHub Actions

Two more modes are the steps of the GitHub planner job (`cigen_plan`), which plans a whole workflow before any job
starts. A workflow with [`skip: planner`](/docs/skipping/#the-planner) runs them, from 0.2.1.

```sh
cigen plan --github-hashes --github-job build --github-job test:build/test
cigen plan --github-decide --github-job build --github-job test --hit build=true --hit test=false --needs test=build
```

`--github-hashes` writes each job's hash to `$GITHUB_OUTPUT` as `hash_<name>`: the hash `cigen hash --job` gives the
job itself. A job it can't hash gets a one-off value no pass is recorded under, so it runs. `--runs-on` gives what
the runner of a job that states [`runner_platform`](/docs/jobs/#image) resolved to, as for `cigen hash`; the generated
planner job and each hash step evaluate the same expression, so both get the same hash.

`--github-windows-job <name>` marks a planned job on a GitHub-hosted Windows image (`windows-latest`, `windows-2025`,
`windows-11-arm`). `--github-hashes` hashes it with that runner's checkout settings (`core.autocrlf=true`), so its CRLF
checkout gets the same hash.

`--github-decide` writes `plan_<name>=run` or `plan_<name>=skip` for every job at once, and a table of the reasons to
the step summary. A job skips only when its lookup's `cache-hit` is exactly `true`; a miss, or a lookup that failed and
left it empty, means it runs. A job that a running job needs runs too, since a skipped job leaves no outputs or
artifacts behind, unless it's in that job's [`after`](/docs/jobs/#after) (`--after`). A job a running job downloads from
only across another job's `after` is given as a `--needs` edge too, so it runs as well. A need also may skip when the
running job restores its [`artifacts:`](/docs/skipping/#handing-outputs-on-with-artifacts) from its pass and takes
nothing else from it, given as `--restores`. `--run-attempt` above 1 ("re-run
all jobs"), `--force true` and `--event schedule` run every job.

| Option                                  | What it does                                                                                                         |
| --------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `--github-job <name>[:<id>][=<digest>]` | A planned job: its generated name, its id in the config, and its modules digest.                                     |
| `--github-matrix <name>=<json>`         | The entry of a job that is an instance of a cigen `matrix:` job, as JSON.                                            |
| `--hit <name>=<value>`                  | The job's lookup result (its `cache-hit` output). Once per job.                                                      |
| `--always <name>=<reason>`              | A job the planner doesn't plan, which always runs. Once per job.                                                     |
| `--needs <job>=<need>`                  | An edge of the workflow's job graph: a job with two needs is named twice.                                            |
| `--after <job>=<after>`                 | An edge that's also a `--needs` edge, to a job in the job's `after`: it may skip.                                    |
| `--restores <job>=<need>`               | An edge that's also a `--needs` edge, to a need whose `artifacts:` the job restores: it may skip.                    |
| `--run-attempt <n>`                     | `github.run_attempt`.                                                                                                |
| `--force <value>`                       | `true` runs every job.                                                                                               |
| `--event <name>`                        | `github.event_name`: `schedule` runs every job.                                                                      |
| `--store-url <url>`                     | Look the jobs up in a pass-record store, in place of `--hit`: an HTTP store's base URL, or `s3://<bucket>/<prefix>`. |
| `--hash <name>=<hash>`                  | A job's hash (its `hash_<name>` output), for `--store-url` or `--queue-passes`.                                      |
| `--queue-passes <file>`                 | The passes a merge group handed on: see below.                                                                       |
| `--queue-run <id>`                      | The merge group run the `--queue-passes` file came from, named in the reasons.                                       |
| `--generation <n>`                      | The key generation, for `--store-url`. Default `0`.                                                                  |
| `--s3-region <region>`                  | The bucket's region (`auto` for Cloudflare R2), for an `s3://` store. Required there.                                |
| `--s3-endpoint <url>`                   | The S3 API's base URL, for an `s3://` store; AWS's regional endpoint when left out.                                  |
| `--s3-repository <id>`                  | The repository whose passes these are (`github.repository_id`), for an `s3://` store. Required there.                |

With `--store-url`, the planner asks the store itself, in batches of 256 keys, signed in with the job's GitHub OIDC
token (audience `cigen`; the job needs `id-token: write`). One 10-second deadline covers the token request and every
batch (2 seconds a call, no retries). Without a token request (a fork's pull request), it asks without one, naming the
repository by `GITHUB_REPOSITORY_ID`, and the store answers with the repository's trusted passes only if it's public. A
job skips only on a pass the store found for its exact key. Everything else runs every job, with a warning: no token and
no repository id, a failed token request, a store that's down, slow or answers with anything but the protocol's 2xx JSON
for the keys asked about. Naming a job twice in `--hash` or `--hit` is an error.

With `--queue-passes`, on a `push` the plan also skips a job whose line in the file, `<job>
<hash>`, holds exactly its `--hash`, and writes `queued_<name>=true` for it so the gate records `main`'s pass. A missing
file counts nothing; a file that isn't such lines counts nothing, with a warning. Any other event ignores the file. The
generated planner gives it the file the merge group that tested the pushed commit uploaded, found with
`cigen plan --github-queue-run`: that mode reads `GITHUB_API_URL`, `GITHUB_REPOSITORY`, `GITHUB_REPOSITORY_ID`,
`GITHUB_SHA`, `GITHUB_WORKFLOW_REF` and a token in `CIGEN_GITHUB_TOKEN`, and writes `run_id` and `artifact` to
`$GITHUB_OUTPUT` for the newest successful merge group run of that commit, workflow file and repository, or nothing
(with a warning when it couldn't tell). See [`main` after the queue](/docs/skipping/#main-after-the-queue).

With an `s3://` store it asks the bucket for each job's object, 8 at a time, under the same deadlines, signed with the
key in `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` (no token). A pass is the object at
`<prefix><repository>/cigen/<scheme>/<generation>/<job>/<hash>` whose JSON names that key; a missing object (404, or
403 for a key that can't list the bucket) is a miss. No keys (a fork's pull request), a bucket that's down or slow, a
5xx, a redirect, an object that isn't the key's record, or every key refused runs every job, with a warning.
`pass_store:` in the config generates these flags ([skipping](/docs/skipping/#an-s3-or-r2-bucket)).

## `cigen flags`

```sh
cigen flags --out /tmp/cigen/flags
```

A CircleCI setup job runs it for a config with [commit flags](/docs/configuration/#commit-flags). It reads the subject
of the checked-out commit with `git`, looks for each flag's text in it, and writes what that decides into `--out`:
`off`, the jobs (as generated) whose `run_if_flag` names no flag that's set; `gated`, every job with a `run_if_flag`
(each one name a line, ending with a `# end` line, so a list that's cut short is refused); `none/`, the same as if no
flag were set, for a scheduled pipeline; and `rerun`, present when a set flag has `effect: rerun`. On a pull request
from a fork (`CIRCLE_PR_REPONAME` or `CIRCLE_PR_USERNAME` set), only flags with `forks: true` count. It prints the flags
it found and the jobs it leaves out. The subject is never evaluated: it doesn't pass through the command line, an
environment variable or a shell.

| Option             | What it does                                              |
| ------------------ | --------------------------------------------------------- |
| `--out <dir>`      | Where to write `off`, `gated`, `none/` and `rerun`.       |
| `--config <path>`  | The config. Default: the one in `--base-dir`.             |
| `--base-dir <dir>` | The checkout whose commit's subject is read. Default `.`. |

## `cigen record`

Records the passes a GitHub Actions run earned in a pass-record store: an HTTP store, signed in with the job's OIDC
token, or an S3 bucket, with the key in `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`:

```sh
cigen record --store-url https://store.example/cigen --job build=9f2c... --job test=0b1d...
```

It records only under `push`, `pull_request`, `merge_group`, `workflow_dispatch` and `schedule` runs; under any other
event it records nothing. A pass is never needed for a run to be correct, so a record that fails (no token, refused,
over quota, the store down) prints a warning and the command still succeeds. The store decides each pass's scope from
the token: a push to the default branch writes passes every run reads, and any other ref passes only it reads. A job
given an empty hash (one that didn't pass) is skipped. `pass_store:` in the config generates it in `cigen_gate`.

A bucket can't tell runs apart, so with an `s3://` store `cigen record` records only on a push to a trusted branch: one
named by `--trusted-branch`, or, without any, the repository's default branch (from the event payload at
`GITHUB_EVENT_PATH`). Any other run records nothing and says so. Without keys, it says which variables are missing.

| Option                                                                | What it does                                                                                               |
| --------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `--store-url <url>`                                                   | The store's base URL, or `s3://<bucket>/<prefix>`.                                                         |
| `--job <name>=<hash>`                                                 | A job that passed, by its generated name, at its hash.                                                     |
| `--generation <n>`                                                    | The key generation. Default `0`.                                                                           |
| `--s3-region <region>`, `--s3-endpoint <url>`, `--s3-repository <id>` | As for `cigen plan`.                                                                                       |
| `--trusted-branch <name>`                                             | A branch whose pushes record into an `s3://` store. Repeat it for several; the default branch without any. |

## `cigen check-toolchains`

Checks, before a job records its pass, that the Rust toolchains it installed are the ones its hash covered. The file is
the one `cigen hash --toolchains` wrote: the job's hash, and each floating channel that hash resolved, with the
manifest's sha256 (`{"hash": "…", "toolchains": {"stable": "…"}}`). `--hash` is the job's hash, which the file must
name, so a step that overwrote the file can't make the job record.

```sh
cigen check-toolchains "$RUNNER_TEMP/cigen-toolchains.json" --hash "$JOB_HASH"
```

For each toolchain it reads the start of the manifest checksum rustup kept when it installed or updated it
(`$RUSTUP_HOME/update-hashes/<channel>-<host>`, `~/.rustup` by default). The host is the one the toolchain names
(`stable-aarch64-apple-darwin`), else rustup's default host (`rustup show`) when it has the channel for several. It
exits 0 when every one matches, or when the file names none. On a mismatch, or when it can't tell, it prints a
warning annotation naming the toolchain and both checksums and exits 1, and the generated record step then records
nothing, so the job runs again next time. A missing or unreadable file can't tell: the hash step always writes one, so
something removed it. Nor can a file that names another hash, or an empty `--hash`. The job's own result doesn't
change. Generated workflows run it in each module job's record step, with the file outside the checkout
(`$RUNNER_TEMP` on GitHub, `/tmp` on CircleCI), where a `git clean` doesn't reach it. A CircleCI job with
`parallelism` records through a separate job: each container saves rustup's `update-hashes` to the workspace, and the
recorder checks every container's against the file, recording nothing if any is missing or differs.

## `cigen replay`

Estimates how many job runs cigen would have skipped over the project's git history, with no CI. It's an estimate from
a model that assumes every run passed. See [estimate skipping](/docs/replay/) for the model and every option.

```sh
cigen replay --last 100 --workflow ci
cigen replay --last 200 --config ../my-cigen.yml --format json
```

Replay never runs a [command input](/docs/inputs/#command-inputs). By default a job with one counts as running on every
commit, and `--assume-fixed-commands` treats what the command prints as never changing, for the
upper bound.

## `cigen analyze`

Reports the CI best practices a repository's GitHub workflows have and miss, with the edits that fix each one, for
any repository. See [analyze CI](/docs/analyze/) for the rules, the JSON and the baseline.

```sh
cigen analyze --format json
cigen analyze --fix-safe
cigen analyze --write-baseline && cigen analyze --fail-on-new
```

| Flag                  | What it does                                                                                                       |
| --------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `--base-dir <dir>`    | The repository to read. Default `.`.                                                                               |
| `--format text\|json` | A report for a person (default) or the JSON for an agent.                                                          |
| `--rule <id>`         | Run only this rule; repeat for more.                                                                               |
| `--path <file>`       | Report only this workflow file's findings. An error when it names no workflow file.                                |
| `--finding <id>`      | Report only this finding; repeat for more. Each finding's `verify` runs it.                                        |
| `--baseline <file>`   | The baseline to read or write. Default `.cigen/analyze-baseline.yml`.                                              |
| `--write-baseline`    | Write every current finding to the baseline, keeping each entry's `reason`.                                        |
| `--prune`             | With `--write-baseline`, drop entries no finding matches, of the rules that ran. Not with `--path` or `--finding`. |
| `--fail-on-new`       | Exit 1 when there's a new finding or an unreadable workflow file.                                                  |
| `--fix <id>`          | Apply this finding's edits; repeat for more.                                                                       |
| `--fix-safe`          | Apply every new finding's edits that are high confidence and keep assurance.                                       |

It exits 0 when it ran, and 1 when `--fail-on-new` found something, or a `--fix` or `--fix-safe` finding couldn't be
fixed (the others are still applied, and stderr says why). A wrong flag, rule id, path or finding id is an error, exit
2 for a flag clap rejects and 1 for the rest, with a message saying what to change.

## `cigen trace`

Writes a GitHub Actions run's jobs and steps as a Chrome trace, to open in
[Perfetto](https://ui.perfetto.dev) or `chrome://tracing` and see where the run's time went: which job the run waited
for, which ran one after another when they could overlap, and how long each sat in the queue.

```sh
cigen trace https://github.com/<owner>/<repo>/actions/runs/<id> -o run.json
GH_TOKEN=$(gh auth token) cigen trace <id> --repo <owner>/<repo> > run.json
```

| Flag                    | What it does                                                                     |
| ----------------------- | -------------------------------------------------------------------------------- |
| `<run>`                 | The run's URL (an attempt's URL picks that attempt; else the latest), or its ID. |
| `--repo <owner>/<repo>` | The repository a run's ID is in.                                                 |
| `-o, --output <file>`   | Write the trace there rather than to stdout.                                     |

Each job gets a track, named with its runner: the wait in the queue, then the job, with its steps nested inside it.
A job that never started (skipped, or cancelled in the queue) is a marker. Time zero is when the attempt started, and a
run still going says so in its title, its running jobs and steps ending when it was read. The first track,
`critical path`, repeats the jobs the run's end waited for: from the job that finished last, back through the job it
`needs` that finished last, read from the workflow file at the run's commit. A job's `name:` with an expression
(`Test ${{ matrix.os }}`) matches as a pattern, the expression standing for any text, before a matrix instance's name
without its values (`Build (linux)` is `Build (${{ matrix.os }})` rather than a job named `Build`); where two jobs could
have the name, cigen calls it ambiguous rather than guess, and where that or a need matching no job of the run stops the
path, it warns. When cigen can't read that file, it says so and the critical path is only the last job. An attempt's URL
(`…/attempts/1`) traces that attempt as it ran, from its own start. It reads public repositories without a token; a
private one needs `GH_TOKEN` or `GITHUB_TOKEN`, sent only to `GITHUB_API_URL` (`https://api.github.com` unless set) when
that is HTTPS or this machine. When the API lists fewer jobs than it counts, cigen warns, and a redirect (a renamed
repository) is an error naming where it points. It doesn't yet show the hashes or plans of a cigen planner's jobs, or
read CircleCI.

## Environment

| Variable              | What it does                                                                                                                                                 |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `CIGEN_PLUGIN_DIR`    | The directory that holds the provider binaries.                                                                                                              |
| `CIGEN_RUST_DIST_URL` | Where floating Rust channels are resolved. Default `https://static.rust-lang.org`.                                                                           |
| `CIGEN_NODE_DIST_URL` | Where loose Node versions are resolved (its `index.json`). Default `https://nodejs.org/dist`.                                                                |
| `CIGEN_RUST_CHANNELS` | The Rust manifests a planner resolved, for `cigen hash --rust-channels`.                                                                                     |
| `CIGEN_ACTIONS_TOKEN` | A token that can read private or internal action repositories, sent to the run's own server when resolving an action's tag or branch, or fetching its files. |
| `CIGEN_ACTION_REFS`   | The commits a planner resolved the job's actions' tags and branches to, as `owner/repo@ref` → commit. Set by the generated hash step; don't set it yourself. |
