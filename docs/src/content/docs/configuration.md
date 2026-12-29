---
title: Configuration
description: One schema in two layouts, strict keys, JSON schemas for editors, top-level keys, workflow settings and provider blocks.
---

A cigen config is one document. You can keep it in a single `cigen.yml` file, or split the same document into files
under `.cigen/`. Both layouts load to the same config and generate the same files.

## The single-file layout

```yaml
# cigen.yml
provider: github

input_groups:
  rust: ['src/**/*.rs', 'Cargo.toml', 'Cargo.lock']

workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        inputs: '@rust'
        steps:
          - run: cargo test
```

## The split layout

The same config, as files under `.cigen/`:

```yaml
# .cigen/config.yml
provider: github

input_groups:
  rust: ['src/**/*.rs', 'Cargo.toml', 'Cargo.lock']
```

```yaml
# .cigen/workflows/ci/jobs/test.yml
image: rust:latest
inputs: '@rust'
steps:
  - run: cargo test
```

Where each part of the document goes:

| File                                                           | Holds                                                                                                    |
| -------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `.cigen/config.yml`                                            | Top-level keys. Required, with at least `provider`.                                                      |
| `.cigen/config/*.yml`                                          | More top-level keys, merged into `config.yml`.                                                           |
| `.cigen/commands/<name>.yml`                                   | `commands.<name>`                                                                                        |
| `.cigen/templates/<name>.yml`                                  | `templates.<name>`                                                                                       |
| `.cigen/workflows/<name>.yml` or `workflows/<name>/config.yml` | `workflows.<name>`: the workflow's settings                                                              |
| `.cigen/workflows/<name>/jobs/<job>.yml`                       | `workflows.<name>.jobs.<job>`                                                                            |
| `.cigen/*.star`                                                | Code that registers jobs, commands, templates and workflow settings ([Code in .cigen/](/docs/starlark/)) |

Jobs in subdirectories get ids with a slash: `workflows/ci/jobs/build/compile.yml` is the job `build/compile`.

Two rules keep the layouts equivalent:

- A repository with both `cigen.yml` and `.cigen/` is an error. Keep one. A `.cigen/` beside `cigen.yml` counts only
  if it holds config (`config.yml`, `config/`, `commands/`, `templates/` or `workflows/`): the
  generated skip steps keep files of their own there (`bin/`, `cache/`, `skip-cache/`).
- Every key is defined in one place. Setting the same key in two files is an error that names both files.

## Strict keys

The top level, workflow settings and jobs only accept the keys on these pages. Anything else is an error that names the
file and the key, and says what to write instead:

```yaml
# cigen.yml
# error: did you mean `steps`?
provider: github
workflows:
  ci:
    jobs:
      test:
        stpes:
          - run: cargo test
```

Keys from older cigen versions say what they're called now (`requires` is `needs`, `source_files` is `inputs`). Keys
that only one provider understands say which provider block to move them into:

```yaml
# cigen.yml
# error: it's CircleCI-only: move it into a `circleci:` block.
provider: circleci
workflows:
  ci:
    jobs:
      test:
        resource_class: large
        steps:
          - run: cargo test
```

Commands and package specs still accept keys cigen doesn't know. Steps keep every key they're given and pass it to
the provider: see [other step keys](/docs/steps-and-commands/#other-step-keys).

## JSON schemas

cigen publishes JSON schemas generated from the same types the loader uses, so they're as strict as cigen is: an unknown
key is a schema error everywhere except inside provider blocks, commands, steps and package specs. Point your editor at
one for completion and errors as you type.

| Schema                                                                                                           | For                                                                    |
| ---------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| [`cigen.schema.json`](https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/cigen.schema.json)       | `cigen.yml`, `.cigen/config.yml` and `.cigen/config/*.yml`             |
| [`workflow.schema.json`](https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/workflow.schema.json) | `.cigen/workflows/<name>.yml` and `.cigen/workflows/<name>/config.yml` |
| [`job.schema.json`](https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/job.schema.json)           | `.cigen/workflows/<name>/jobs/**/*.yml`                                |
| [`command.schema.json`](https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/command.schema.json)   | `.cigen/commands/<name>.yml`                                           |
| [`template.schema.json`](https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/template.schema.json) | `.cigen/templates/<name>.yml`                                          |

The top level of a config accepts a `$schema` key:

```yaml
# cigen.yml
$schema: https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/cigen.schema.json
provider: github

workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        steps:
          - run: cargo test
```

The other files don't, so name their schema in a comment that editors using the YAML language server read:

```yaml
# .cigen/config.yml
provider: github
```

```yaml
# .cigen/workflows/ci/jobs/test.yml
# yaml-language-server: $schema=https://raw.githubusercontent.com/DocSpring/cigen/main/schemas/v1/job.schema.json
image: rust:latest
steps:
  - run: cargo test
```

## Top-level keys

| Key               | What it is                                                                                                                                                                                                                                                       |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `provider`        | Required. `github`, `circleci`, or a list of both.                                                                                                                                                                                                               |
| `default_branch`  | The repository's default branch, `main` unless set. See [the default branch](#the-default-branch).                                                                                                                                                               |
| `input_groups`    | Named lists of globs that jobs reference as `@name`. See [inputs](/docs/inputs/).                                                                                                                                                                                |
| `unclaimed`       | Globs of files no job needs, on purpose. See [unclaimed files](/docs/inputs/#unclaimed-files).                                                                                                                                                                   |
| `strict_inputs`   | `false` sets aside the steps cigen can't read all of, with a warning, rather than failing `generate`. Default `true`; a workflow or job may set its own. See [trusting a step](/docs/inputs/#strict_inputs).                                                     |
| `runner_speedups` | GitHub only: the machine settings cigen applies first thing on a GitHub-hosted Linux runner (`nodiscard`, `git`, `apt`, `docker`, `docker_ram_disk`). `false` turns them off; a mapping changes the keys it names. See [runner speedups](/docs/runner-speedups/) |
| `local_clone`     | On self-hosted runners, the folder of mirrors each checkout borrows objects from, or `{ path, timeout }`; `false` turns it off. See [local clone](/docs/local-clone/)                                                                                            |
| `services`        | Service containers jobs can name. See [jobs](/docs/jobs/#services).                                                                                                                                                                                              |
| `commands`        | Reusable steps. See [steps and commands](/docs/steps-and-commands/).                                                                                                                                                                                             |
| `templates`       | Settings several jobs share, which a job takes with `extends`. See [jobs](/docs/jobs/#templates).                                                                                                                                                                |
| `cigen_install`   | How jobs that skip get cigen. See [skipping](/docs/skipping/#installing-cigen-on-the-runner).                                                                                                                                                                    |
| `pass_store`      | Where `skip: planner` workflows keep their passes: an HTTP pass-record store (`url`), or an S3-compatible bucket (`s3`, GitHub Actions only). CircleCI pipelines use `url` too. See [skipping](/docs/skipping/#an-http-pass-store).                              |
| `planner`         | The settings of every `skip: planner` workflow's planner and gate: `{ runs_on: <label or labels>, checkout: sparse }`. See [skipping](/docs/skipping/#the-planners-runner).                                                                                      |
| `act`             | `{ node: true }` gives GitHub jobs that use certain JavaScript actions a step that installs Node, run only under [`act`](#running-locally-with-act). See there for which jobs. Off by default.                                                                   |
| `flags`           | CircleCI only: commit flags, a text in the built commit's subject that makes more run. See [commit flags](#commit-flags).                                                                                                                                        |
| `placements`      | CircleCI only: `{ command, force_default }`, how each job's placement is chosen. See [placements](#placements).                                                                                                                                                  |
| `workflows`       | Workflows by name. Each holds its settings and its `jobs`.                                                                                                                                                                                                       |
| `github`          | Passed to the GitHub provider untouched, except `runner_labels` (unreleased, on main). See [provider blocks](#provider-blocks).                                                                                                                                  |
| `circleci`        | Passed to the CircleCI provider untouched.                                                                                                                                                                                                                       |
| `$schema`         | Ignored by cigen, so an editor can find the [JSON schema](#json-schemas).                                                                                                                                                                                        |

### The default branch

`default_branch` names the repository's default branch, for a repository whose default branch
isn't `main`:

```yaml
# cigen.yml
provider: circleci
default_branch: master
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: make test
```

- **GitHub Actions:** a workflow with no `triggers:` and no `on:` runs on pushes to it, pull requests and merge
  queues. Without the setting it runs on pushes to `main`, so in a `master` repository it would never run on a push
  to the default branch, and pull requests would have no passes to reuse. Runs already read the default branch from
  the event wherever they record or trust passes, so explicit `triggers:` need nothing more.
- **CircleCI:** a pipeline looks a job's pass up under its own branch, then this one. `trust_branch_passes` trusts
  other branches' passes on it, and a job that takes [outputs](/docs/skipping/#handing-outputs-on-with-artifacts)
  falls back to its producers' outputs saved on it. A module's unset `save_branch` is still `main` on CircleCI: set
  it too.
- **`cigen replay`** reads a workflow with no `triggers:` as running on pushes to it.

The value must be a branch name git accepts (`git check-ref-format --branch`), or `generate` fails. `cigen validate`
warns (`default_branch_unset`) when the checkout's `origin/HEAD` names another branch and `default_branch` isn't set.
A CI checkout often has no `origin/HEAD`, so cigen never reads the default branch from git when generating.

A config with no `provider` is an error:

```yaml
# cigen.yml
# error: no CI provider configured
workflows:
  ci:
    jobs:
      test:
        steps:
          - run: cargo test
```

## Commit flags

On CircleCI, a commit's subject can ask for more of the pipeline: `[run all]` to run every job again whatever passed
before, `[extra]` to add jobs that don't run by default. Declare each flag under `flags`, and give the jobs that wait
for one `run_if_flag`:

```yaml
# cigen.yml
provider: circleci
flags:
  run_all: { subject: '[run all]', effect: rerun }
  extra: { subject: '[extra]' }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: make
      extra_tests:
        image: cimg/base:current
        run_if_flag: [extra]
        inputs: ['src/**']
        steps:
          - run: make extra-tests
```

| Key         | What it is                                                                                                                                           |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `subject`   | The text that sets the flag when the commit's subject (its first line) contains it, as written and with case.                                        |
| `parameter` | A boolean pipeline parameter that also sets the flag when a pipeline is started with it `true`. See below.                                           |
| `effect`    | `rerun`: every job runs whatever passed before, as with `skip_cache`, and still records its pass. A job waiting for another flag still waits for it. |
| `forks`     | `true` lets a pull request from a fork set the flag. Off by default.                                                                                 |

A flag needs a `subject`, a `parameter` or both. A job with `run_if_flag` (one flag or a list) runs only when one of
them is set. Otherwise the setup job leaves
it out of the pipeline, and `cigen_gate` doesn't wait for it. A job that `needs` it must wait for the same flags (or
some of them), since it couldn't run without it; `after` may name it freely. A flag can only make more run: there's no
way to write one that skips a job or reuses a pass, because a commit's subject is free text from anyone who can push.

- **How it's read:** the setup job runs `cigen flags`, which reads the message of the commit it checked out with `git`
  and looks for each flag's text in its first line. The subject never passes through a `<< >>` value, an environment
  variable or a shell, so nothing in it is evaluated. Only that commit counts, never the others in the push, and a flag
  anywhere after the first line doesn't count, even without a blank line before it.
- **Reverts and merges:** a revert's subject quotes the original (`Revert "Add [extra]"`), and a flag matches anywhere
  in the subject, so reverting a flagged commit sets its flag again. A merge sets one only if its own subject has the
  text: GitHub's merge commit names the pull request, not its commits, and a squash commit's subject is the pull
  request's title.
- **Pull requests from forks:** CircleCI sets `CIRCLE_PR_REPONAME` only for those, and their flags are ignored unless
  the flag says `forks: true`, so a fork's author can't make the pipeline run more than its defaults.
- **Pipeline parameters**: cigen declares a flag's `parameter` as a boolean pipeline parameter
  that defaults to `false`. A pipeline started with it `true` (through the API, by hand, or by a schedule that passes
  it) sets the flag, on any branch and on a fork's pull request too, since whoever started the pipeline chose it. A
  second schedule that passes `weekly: true` can run what a nightly one leaves out:

  ```yaml
  # cigen.yml
  provider: circleci
  flags:
    run_all: { subject: '[run all]', parameter: run_all_jobs }
    weekly: { parameter: weekly }
  workflows:
    ci:
      jobs:
        arm_build:
          image: cimg/base:current
          run_if_flag: [run_all, weekly]
          steps:
            - run: make arm
  ```

  The parameter's name must not be one cigen declares itself (`skip_cache`, `cigen_flags_unhonoured`,
  `run_<workflow>`) or one `circleci: { parameters }` declares.

- **Scheduled pipelines** ignore the commit's flags: every job without `run_if_flag` runs, and the flag-gated ones
  stay out unless a flag's parameter is set. Tag
  and API-triggered pipelines read the flags of the commit they check out, like a push.
- **Adding `run_if_flag`** to a job changes its hash once, so its first pipeline with it runs it again.
- **If it can't tell:** a flag-gated job runs only when `cigen flags` read the subject and found its flag. When
  `cigen flags` fails, or the plan fails after a flag switched jobs on, the setup job continues with
  `.circleci/ungated.yml` (the continued config without the flag-gated jobs, which generation writes beside `main.yml`),
  so every other job runs. Then the setup job and `cigen_gate` both fail with a message saying so: the pipeline isn't
  green as if the flagged jobs had run. Push again or rerun the pipeline to run them. If `ungated.yml` isn't committed,
  the flags still decide which jobs run, but a failed plan has nothing safe to continue with, so the setup job fails
  before continuing: commit it with the rest of `.circleci/`. When `.circleci/` is older than `.cigen/` (a job's
  `run_if_flag` added, removed or renamed and not regenerated, or `ungated.yml` older than `main.yml` or edited), the
  setup job fails before continuing too, on every commit, saying to run `cigen generate` and push: once the generated
  files are stale, `ungated.yml` can't be trusted either, so no job runs. A scheduled pipeline ignores flags, so failing
  to read them there fails nothing. Without `ungated.yml` (deleted by hand), only part of that drift is caught: a job
  removed from `.cigen/` or taken off its flag, or a matrix value removed, still runs from the old `main.yml` on every
  commit. A job `.cigen/` gates never runs that way.
- **A message that starts with a blank line** (git removes one unless it's committed with `--cleanup=verbatim`) has
  an empty first line, so no flag is found in it.

GitHub Actions doesn't read commit flags yet: `flags` or `run_if_flag` in a GitHub config is an error.

## Workflow settings

Everything under `workflows.<name>` other than `jobs`:

| Key                      | What it is                                                                                                                                                                                                                             |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `triggers`               | What starts the workflow: `pushes`, `tags`, `pull_requests`, `schedules` and `manual`. See [triggers](#triggers).                                                                                                                      |
| `github`                 | GitHub workflow keys, such as `on`, `permissions` and `concurrency`.                                                                                                                                                                   |
| `circleci`               | CircleCI workflow keys.                                                                                                                                                                                                                |
| `run_when`               | CircleCI only: conditions on pipeline parameters (`parameter`, `equals`) that decide whether the workflow runs.                                                                                                                        |
| `stage_prefix`           | `true` to name generated jobs after their full id: `build/compile` becomes `build_compile`. By default it's `compile`.                                                                                                                 |
| `stage_prefix_separator` | What replaces the slash when `stage_prefix` is on. Default `_`.                                                                                                                                                                        |
| `skip`                   | GitHub only: `in_job` (the default) or `planner`. See [skipping](/docs/skipping/#the-planner). From 0.2.1.                                                                                                                             |
| `strict_inputs`          | The workflow's jobs' `strict_inputs`, in place of the top-level one. See [trusting a step](/docs/inputs/#strict_inputs).                                                                                                               |
| `runner_speedups`        | The workflow's jobs' [runner speedups](/docs/runner-speedups/), changing the top-level setting key by key                                                                                                                              |
| `local_clone`            | The workflow's jobs' [local clone](/docs/local-clone/), changing the top-level setting key by key                                                                                                                                      |
| `planner`                | With `skip: planner`, the workflow's own planner settings: each key it sets (`runs_on`, `checkout`) wins over the top-level `planner:`'s, and `gate_name` names the gate's check. See [skipping](/docs/skipping/#the-planners-runner). |
| `toolchains`             | The toolchains each job that sets none of its own (or through a template) hashes the files of. See [toolchains](/docs/inputs/#from-a-template-or-the-workflow).                                                                        |
| `runs_on`                | GitHub only: the runner of each job that names none of its own, in place of `ubuntu-latest`. See [jobs](/docs/jobs/#a-workflows-runner).                                                                                               |

A GitHub workflow without an `on:` runs on pull requests and on pushes to `main`.

### Triggers

> In 0.2.2 and earlier, write each provider's own triggers in its block, such as
> `github: { on: }`.

`triggers:` says what starts a workflow, in a form cigen renders for each provider, so a config doesn't repeat it in
every provider block. Without it, each provider's default applies.

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    triggers:
      pushes: [main, 'release/**', '!release/old/**']
      tags: ['v*']
      pull_requests: [main]
      schedules:
        - name: nightly
          cron: '0 3 * * *'
      manual: true
    jobs:
      test:
        image: rust:latest
        steps:
          - run: cargo test
```

- **`pushes`** and **`tags`** select the branches and tags whose pushes start a run, with [GitHub's filter
  patterns](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#filter-pattern-cheat-sheet):
  `*` matches within one `/`-separated part and `**` across them, `?` and `+` make the character or `[...]` before them
  optional or repeated, and `\` makes the next character literal. Patterns are read in order, and the last one that
  matches decides: `!release/old/**` leaves out what `release/**` took in, and a later pattern can take it back. A list
  needs at least one pattern without `!`. With only `pushes`, a tag push starts nothing; with only `tags`, a branch push
  starts nothing.
- **`pull_requests`** is `true` for any base branch, or patterns the base branch must match. It also runs the workflow
  in [merge queues](/docs/skipping/#merge-queues) into those base branches, as the default does.
- **`schedules`** each have a `name` and a five-field `cron` in UTC. A [scheduled run](/docs/skipping/#scheduled-runs)
  runs every job, even ones that passed. GitHub Actions has no name for a schedule, so there the name isn't written
  anywhere; on CircleCI, the name is what a scheduled pipeline is matched by.
- **`manual`** lets the workflow be started by hand. With `skip: planner`, a manual run skips what passed unless
  `cigen_force` is ticked.

On GitHub Actions, `triggers:` becomes the workflow's `on:`, so setting `on:` in the workflow's `github:` block too is
an error: use that block's `on:` for events `triggers:` doesn't name. A pattern or cron that isn't valid, or that
GitHub's rules leave undefined (`*?`, `***`, `[^a]`), is an error that says what to write (`invalid_triggers`).

On CircleCI, every pipeline runs the setup workflow, and `triggers:` becomes the `when:` of the workflow it continues
with:

- **`pushes`** match `<< pipeline.git.branch >>`, with the same patterns read in the same order. CircleCI's pipeline
  says only which branch it builds, so `pushes` runs the workflow on every pipeline for a matching branch that isn't
  scheduled: one started through the API, or a manual run without `run_<workflow>` too, where GitHub runs it only for a
  push.
- **`pull_requests`** runs on every branch: a CircleCI pipeline builds a branch and knows nothing of a pull request's
  base, so base branches are a warning (`circleci_ignores_pull_request_bases`), and the project's "Only build pull
  requests" setting decides which branches get pipelines. A pull request from a fork builds `pull/<number>`, which
  `pull_requests` runs on and `pushes: [main]` doesn't.
- **`manual`** declares a boolean pipeline parameter, `run_<workflow>`: a pipeline started by hand or through the API
  with it set runs the workflow on any branch, and skips what passed unless `skip_cache` is set too.
- **`schedules`** run the workflow in a scheduled pipeline, told apart by the top-level
  `circleci: { scheduled_pipeline_signal }` ([scheduled runs](/docs/skipping/#scheduled-runs)). With
  `pipeline.schedule.name`, a schedule runs the workflows that list its name. With `pipeline.trigger.type` (the
  default), CircleCI says only that a pipeline is scheduled, so every scheduled pipeline runs every workflow with
  `schedules`, and workflows that list different names are an error. With `none`, `schedules` is an error. A workflow
  with `triggers:` and no `schedules` never runs in a scheduled pipeline; one without `triggers:` runs in every
  pipeline, as before. cigen doesn't create the schedule: add it in the project's settings, under the same name, and
  its timing there is the one that counts (the `cron` is written only for GitHub Actions).
- **`tags`** run the workflow in a tag pipeline whose tag the patterns take, read as `pushes`
  are (`*` stops at a `/`, `**` doesn't; the last pattern that matches decides). CircleCI runs no job for a tag
  without a tag filter, so every job of the workflow, its gate included, and the setup job get
  `filters: { tags: { only: /.*/ } }`, and its `pushes` and `pull_requests` then also say the tag is empty. A
  workflow without `tags` runs nothing in a tag pipeline. A tag pipeline never skips and never records a pass: a
  pass on a branch says nothing about a release (a job can read `<< pipeline.git.tag >>` or `$CIRCLE_TAG`), and a
  tag is pushed once, so its own passes would almost never be reused.

A workflow's settings are part of each of its jobs' hashes, so changing its triggers runs every job once. A workflow
with a gate (on GitHub Actions, one with `skip: planner`; on CircleCI, every workflow) whose triggers leave out pull
requests gets a warning (`gate_without_pull_requests`) naming its gate (`cigen_gate`, or `cigen_gate_<workflow>` when
the provider has several): the check never reports on a pull request, so as a required check it would block every
merge. A workflow no push starts (only `schedules` or `manual`) gets none, and neither does `pushes: ['**']` on
CircleCI, which runs on a pull request's branch too.

### A job's triggers

A job's own `triggers:` limits it to some of its workflow's pipelines. It takes the
workflow's keys, with `schedules` as a list of the workflow's schedule names. A kind of pipeline the job's `triggers:`
leaves out (pushes, tags, pull requests, schedules or runs started by hand) doesn't run it:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    triggers:
      pushes: ['**']
      schedules:
        - { name: nightly, cron: '0 3 * * *' }
    jobs:
      build:
        image: cimg/base:current
        steps:
          - run: make
      deploy_preview:
        image: cimg/base:current
        needs: [build]
        triggers:
          pushes: ['**', '!main']
        steps:
          - run: ./deploy-preview
      flaky_report:
        image: cimg/base:current
        triggers:
          schedules: [nightly]
        steps:
          - run: ./report-flaky-tests
```

`build` runs in every pipeline, `deploy_preview` only on a push to a branch other than `main`, and `flaky_report` only
in the nightly schedule.

On CircleCI:

- **Left out, not skipped:** the setup job leaves the job out of the pipeline, as it does a job whose
  [commit flag](#commit-flags) isn't set. It records no pass and runs no stand-in, and `cigen_gate` doesn't wait for
  it. When the setup job can't tell which pipeline it's in (`cigen flags` fails), or its plan fails, it continues
  without every limited job. It fails afterwards, with the gate, when one of them should have run.
- **Narrowing only:** the workflow needs `triggers:`, and the job may only name what they take. A schedule the
  workflow doesn't list, a kind of pipeline it doesn't run in, and a plain branch or tag its patterns don't take are
  errors.
- **`needs`:** a job that needs a limited job must be left out of the same pipelines or more, or it would wait for a
  job that isn't there. Its `triggers:` must hold the same patterns, or plain names they take. `after` may name a
  limited job freely.
- **Pipelines:** they're read as the workflow's `triggers:` are on CircleCI. `pull_requests` takes every branch, a
  scheduled pipeline is matched by its schedule's name only with `pipeline.schedule.name`, and `manual` takes a
  pipeline started with `run_<workflow>`.
- **Hashing:** `triggers:` is part of the job's definition, so adding or changing it runs the job once.

On GitHub Actions, the `triggers:` become the start of the job's `if:`, read from the run's own
facts: `github.event_name`, the branch or tag, a pull request's base branch and a schedule's cron. The job's own
`github: { if }` still applies after them.

- **Skipped, and explained:** a left-out job shows as skipped. A job that runs `after` it, directly or further on,
  still runs: its `if:` accepts the skip only when the run's facts leave the job out, so a skip for any other reason
  (a failed need) still holds it back. The gate counts the skip as explained.
- **Patterns:** an expression has no glob matching, so a job's patterns are limited to those it can test exactly:
  `**`, a plain name, `<prefix>/**` and, in `pushes` and `tags`, `<stem>*` with no `/` in the stem (`v*`), each
  perhaps with `!` in front. The last pattern a name matches decides, as in GitHub's own filters. A merge group gives
  only its full base ref, so `pull_requests` can't use `<stem>*`.
- **Case:** names match without regard to case, as GitHub compares strings in expressions that way, and exclusions
  too. `pushes: ['**', '!main']` leaves the job out on a branch named `Main` as well, which the workflow's own filters
  would treat as a different branch.
- **Pull requests:** `pull_requests` covers the pull request's runs and its merge group's, as the workflow's does.
- **Schedules:** GitHub tells a workflow's schedules apart only by their cron, so a job may name a schedule only
  together with every other schedule that shares its cron.
- **`needs`** and **narrowing** work as on CircleCI.

### Jobs for branches that change something

On CircleCI, `changed_from_main: true` runs a job only on branches that change its inputs from `main`. It suits a service that deploys from a feature branch only when the branch changes it:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    jobs:
      build_gateway:
        image: cimg/base:current
        inputs: ['gateway/**']
        changed_from_main: true
        steps:
          - run: ./gateway/build-and-push.sh
      deploy_gateway:
        image: cimg/base:current
        needs: [build_gateway]
        changed_from_main: true
        steps:
          - run: ./gateway/deploy.sh
```

A branch that changes `gateway/` runs both jobs on each of its commits. Other branches leave them out, and so does
`main` itself.

- **Compared with the branch's merge base:** each push to `main` records the job's hash for that commit, a baseline,
  whether or not the job runs there. A branch's setup job finds its merge base with `main` and leaves the job out when
  its hash matches the baseline recorded there. A branch behind a `main` that has since changed `gateway/` still has the
  gateway it started from, so it leaves the jobs out rather than deploy an older gateway.
- **Followers:** a marked job with no inputs follows the marked jobs it needs. `deploy_gateway` is left out with
  `build_gateway`. A job that needs a marked job, or runs in the image one builds, must be marked too.
- **Passes as usual:** a marked job that runs still skips on a pass. A deploy that only uses what the build pushed
  can put the build in `after` instead of `needs`, so a later commit reuses the branch's build and still deploys.
- **A baseline is never a pass:** it's kept under a key of its own, and only a push to `main` writes one.
- **Every doubt runs the jobs:** a fork's or a tag's pipeline, a merge base git can't find (the setup job fetches
  `main`, and the history in a shallow clone), a commit `main` never recorded, or a hash `cigen plan` couldn't work
  out. If the setup job can't continue as planned, it fails rather than pass without a job that should have run.
- **Left out, not skipped,** as with a [job's `triggers:`](#a-jobs-triggers): the gate doesn't wait for it.

Baselines live in CircleCI's cache. With an [HTTP `pass_store`](/docs/skipping/#an-http-pass-store-on-circleci), they live in the store,
which keeps a baseline only from a push to its default branch, whatever the job sends. A pipeline without a token, a
fork build's included, looks none up and runs the jobs. GitHub Actions refuses `changed_from_main`.

## Placements

A job may have other forms, each under a placement's name: on a self-hosted runner with its own resource class, say,
when the project's runners have room, and on the provider's machines otherwise. The top level's
`placements: { command }` names a script that prints a `<job>=<placement>` line for each job it places, and each job
lists its forms under `placements:`:

```yaml
# cigen.yml
provider: circleci
placements:
  command: scripts/ci/place-jobs
  force_default: force_cloud
workflows:
  ci:
    jobs:
      compile:
        inputs: ['src/**']
        steps: [{ run: ./compile }]
      test:
        needs: [compile]
        inputs: ['tests/**']
        circleci: { resource_class: large, parallelism: 12 }
        steps: [{ run: ./test }]
        placements:
          home:
            needs: []
            circleci: { resource_class: example/home-runner }
            steps:
              - run: ./wait-for compile
              - run: ./test --processes 12
```

A form's `needs`, `after`, `steps`, `circleci` and [`local_clone`](/docs/local-clone/#on-circleci) each replace the
job's own whole. Anything else stays as the job wrote it, its name and `inputs` included. A form on a self-hosted runner
can set `local_clone` so its checkout borrows from a mirror there, while the job's other forms clone as usual.

- **A hash of its own:** a form runs other steps, so it hashes as the job with the form's keys and the placement's
  name, and a pass under one placement never skips the job under another. Its hash takes in the job's own `needs` as
  well as the form's, so a form that starts sooner and waits for `compile` in a step still reruns after a change only
  `compile` sees.
- **Choosing:** the setup job runs `command` before it hashes the jobs. Each placed job is hashed as its form and runs
  in the job's place, under the job's name, so jobs that need it and the gate see no difference. The form's `needs`
  and `after` decide what it waits for. Every other job runs as written. Pipelines that run every job (`skip_cache`, a
  schedule, a tag, a commit flag that reruns everything) place jobs too.
- **Never a failed pipeline:** a command that fails or runs for more than five minutes places nothing. A line that
  isn't `<job>=<placement>`, names a form the job doesn't have, or places a job twice is ignored. Each case prints a
  warning in the setup job, and the jobs involved run as written. The one exception is a command that couldn't run at
  all: exit 126 (not executable) or 127 (not found, as when the setup image lacks the script's interpreter) fails the
  setup job, naming the setup image. That's a config error, and a green pipeline that placed
  nothing would hide it.
- **`force_default`:** cigen declares this boolean pipeline parameter. A pipeline started with it set to `true` runs
  every job as written, without running the command. Jobs can read it as `<< pipeline.parameters.<name> >>`, so a job that starts the pipeline again can pass it on. `circleci: { parameters }` mustn't declare a
  parameter of the same name.
- **`when_placed:`** a job with `when_placed: [home]` runs only when some job placed under `home` runs, and is left
  out of the pipeline otherwise (the gate doesn't wait for it). It gets the names of the placed jobs that run, sorted
  and space-separated, in `CIGEN_PLACED_JOBS`. Use it for a job that watches the placed jobs, or cleans up after them.
  A placed job that skips on its pass isn't named, and with every placed job skipping, the
  `when_placed` job is left out. The command still chooses before the skips are known: a job hashes as the form it was
  placed in, and its pass is looked up under that hash, so the choice comes first.
  No job may wait for it, and [`after_all`](/docs/jobs/#after_all) leaves it out.
- **A `forced` form**: a pipeline started with `force_default` places nothing, so it leaves a
  `when_placed` job out. That matters for a watcher that starts the pipeline again with `force_default` and cancels
  its own job: CircleCI reports the cancelled job to GitHub as a failed check under the job's name, and that check
  stays red. Give the `when_placed` job a form named `forced`, and a forced pipeline runs the job in that form under
  its own name, so its check replaces the red one:

  ```yaml
  # fragment
  runner_watchdog:
    when_placed: [home]
    steps:
      - run: scripts/ci/runner-watchdog
    placements:
      forced:
        steps:
          - run: echo "Nothing to watch, so this passes"
  ```

  Every other pipeline treats the job as before, and no command places a job under `forced`. Only a `when_placed` job
  has a `forced` form, and it's that job's only form. It needs the top level's `force_default`, and GitHub Actions,
  which has no `force_default`, refuses it.

- **What's generated:** each form is a job definition of its own, `<job>__<placement>` (`test__home`), hashed with
  `cigen hash --job test --placement home`. It has no workflow entry: the setup job puts it in the job's place.
- **Refused** (`invalid_placement`): forms without the top-level `placements:`, providers other than CircleCI, a name
  with anything but letters, digits, `_` and `-` (or with `__`), a form whose id is another job's, `steps` on a job
  with modules (their steps would be lost), a `needs` or `after` outside the workflow, a job with `matrix:` or
  `after_all`, a form that runs in parallel (its own `parallelism`, or the job's when it doesn't replace `circleci`),
  a `when_placed:` placement no job defines, and a job that needs or runs after a `when_placed` job.

## Provider blocks

Anything only one provider understands goes in a `github:` or `circleci:` block: at the top level, in a workflow, or in
a job. When cigen generates for that provider, it merges the block in as if its keys were written beside it, unchanged.
Other providers never see it. On GitHub, the top-level `github:` block is merged into every workflow, and a key the
workflow's own `github:` block sets wins, as a whole value (not merged key by key). A boolean key in any of them is an
error (`boolean_github_key`): YAML 1.1 tools such as PyYAML write GitHub's `on:` as `true:`, which would otherwise leave
the workflow on cigen's default triggers.

The top-level `github:` block may hold one key of cigen's own, `runner_labels` (unreleased, on main), which never
reaches the workflow. It says which platform a runner label runs on, so the planner can plan its jobs. See
[runner labels](/docs/jobs/#runner-labels).

```yaml
# cigen.yml
provider: github
workflows:
  release:
    github:
      on:
        push: { tags: ['v*'] }
      permissions:
        contents: write
      concurrency:
        group: release
    jobs:
      publish:
        image: ubuntu-latest
        github:
          timeout-minutes: 30
          environment:
            name: release
        steps:
          - run: ./scripts/publish.sh
```

GitHub's `on`, `permissions`, `concurrency`, `timeout-minutes`, `if` and `outputs`, and CircleCI's `resource_class`,
`parallelism`, `parameters` and `orbs`, all live in provider blocks.

## Running locally with act

[`act`](https://github.com/nektos/act) runs GitHub Actions workflows on your machine, in Docker. A job with a container
`image` (`rust:latest`) runs its JavaScript actions, the skip cache's included, with Node from that image under `act`,
where GitHub's runners bring their own. If your images lack Node, ask for a step that installs it:

```yaml
# cigen.yml
provider: github
act:
  node: true
workflows:
  ci:
    jobs:
      build:
        image: rust:latest
        steps:
          - uses: actions/setup-node@v4
          - run: make
```

A job gets a step, `if: ${{ env.ACT == 'true' }}`, that installs Debian's `nodejs` when there's no `node`, if it skips
on its inputs (its skip cache is `actions/cache`), downloads an artifact, or uses one of `actions/cache`,
`actions/download-artifact`, `actions/upload-artifact`, `actions/github-script`, `actions/configure-pages`,
`actions/deploy-pages` or `actions/setup-node`. cigen doesn't look inside other actions, so a job whose only JavaScript
action is another one (`dorny/paths-filter`, `actions/setup-python`) gets no step: give its image Node. On GitHub the
step is skipped. Without `act:`, it isn't generated. Under `act`, every job runs: the skip cache is turned off
([skipping](/docs/skipping/)).

## Job ids

Job ids are unique across all workflows: two workflows can't both have a `test` job. Ids starting with `cigen_` (or a
last part that does, like `build/cigen_x`) are reserved for the jobs cigen adds, such as `cigen_gate`. A job in a
subdirectory can name a sibling without its directory: in `build/test`, `needs: [compile]` means `build/compile` when
that job exists.
