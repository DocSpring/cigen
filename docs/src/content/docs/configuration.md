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

| File                                                           | Holds                                               |
| -------------------------------------------------------------- | --------------------------------------------------- |
| `.cigen/config.yml`                                            | Top-level keys. Required, with at least `provider`. |
| `.cigen/config/*.yml`                                          | More top-level keys, merged into `config.yml`.      |
| `.cigen/commands/<name>.yml`                                   | `commands.<name>`                                   |
| `.cigen/workflows/<name>.yml` or `workflows/<name>/config.yml` | `workflows.<name>`: the workflow's settings         |
| `.cigen/workflows/<name>/jobs/<job>.yml`                       | `workflows.<name>.jobs.<job>`                       |

Jobs in subdirectories get ids with a slash: `workflows/ci/jobs/build/compile.yml` is the job `build/compile`.

Two rules keep the layouts equivalent:

- A repository with both `cigen.yml` and `.cigen/` is an error. Keep one. A `.cigen/` beside `cigen.yml` counts only
  if it holds config (`config.yml`, `config/`, `commands/` or `workflows/`): the generated skip steps keep files of
  their own there (`bin/`, `cache/`, `skip-cache/`).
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

Keys from older cigen versions say what they're called now (`requires` is `needs`, `source_files` is `inputs`). Keys that
only one provider understands say which provider block to move them into:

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

| Key             | What it is                                                                                                                                                                                                                                                                      |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `provider`      | Required. `github`, `circleci`, or a list of both.                                                                                                                                                                                                                              |
| `input_groups`  | Named lists of globs that jobs reference as `@name`. See [inputs](/docs/inputs/).                                                                                                                                                                                               |
| `unclaimed`     | Globs of files no job needs, on purpose. See [unclaimed files](/docs/inputs/#unclaimed-files).                                                                                                                                                                                  |
| `services`      | Service containers jobs can name. See [jobs](/docs/jobs/#services).                                                                                                                                                                                                             |
| `commands`      | Reusable steps. See [steps and commands](/docs/steps-and-commands/).                                                                                                                                                                                                            |
| `cigen_install` | How jobs that skip get cigen. See [skipping](/docs/skipping/#installing-cigen-on-the-runner).                                                                                                                                                                                   |
| `pass_store`    | Where `skip: planner` workflows keep their passes: an HTTP pass-record store (`url`), or an S3-compatible bucket (`s3`, GitHub Actions only) (unreleased, on main). CircleCI pipelines use `url` too (unreleased, on main). See [skipping](/docs/skipping/#an-http-pass-store). |
| `planner`       | The runner of every `skip: planner` workflow's planner and gate: `{ runs_on: <label or labels> }`. See [skipping](/docs/skipping/#the-planners-runner) (unreleased, on main).                                                                                                   |
| `act`           | `{ node: true }` gives GitHub jobs that use certain JavaScript actions a step that installs Node, run only under [`act`](#running-locally-with-act). See there for which jobs. Off by default (unreleased, on main).                                                            |
| `flags`         | CircleCI only: commit flags, a text in the built commit's subject that makes more run. See [commit flags](#commit-flags) (unreleased, on main).                                                                                                                                 |
| `workflows`     | Workflows by name. Each holds its settings and its `jobs`.                                                                                                                                                                                                                      |
| `github`        | Passed to the GitHub provider untouched.                                                                                                                                                                                                                                        |
| `circleci`      | Passed to the CircleCI provider untouched.                                                                                                                                                                                                                                      |
| `$schema`       | Ignored by cigen, so an editor can find the [JSON schema](#json-schemas).                                                                                                                                                                                                       |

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

> This section is new (unreleased, on main).

On CircleCI, a commit's subject can ask for more of the pipeline: `[run all]` to run every job again whatever passed before,
`[extra]` to add jobs that don't run by default. Declare each flag under `flags`, and give the jobs that wait for one
`run_if_flag`:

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

| Key       | What it is                                                                                                                                           |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `subject` | Required. The text that sets the flag when the commit's subject (its first line) contains it, as written and with case.                              |
| `effect`  | `rerun`: every job runs whatever passed before, as with `skip_cache`, and still records its pass. A job waiting for another flag still waits for it. |
| `forks`   | `true` lets a pull request from a fork set the flag. Off by default.                                                                                 |
| `values`  | Two values, for a [variant](#variants): jobs read the flag's value rather than waiting for it.                                                       |
| `default` | A variant's value when the commit doesn't set the flag. The other value is the one it gets when the commit does.                                     |

A job with `run_if_flag` (one flag or a list) runs only when the commit sets one of them. Otherwise the setup job leaves
it out of the pipeline, and `cigen_gate` doesn't wait for it. A job that `needs` it must wait for the same flags (or
some of them), since it couldn't run without it; `after` may name it freely. A flag can only make more run: there's no
way to write one that skips a job or reuses a pass, because a commit's subject is free text from anyone who can push.

- **How it's read:** the setup job runs `cigen flags`, which reads the message of the commit it checked out with `git`
  and looks for each flag's text in its first line. The subject never passes through a `<< >>` value, an environment
  variable or a shell, so nothing in it is evaluated. Only that commit counts, never the others in the push, and a flag
  anywhere after the first line doesn't count, even without a blank line before it.
- **Reverts and merges:** their subjects quote the original (`Revert "Add [extra]"`), and a flag matches anywhere in
  the subject, so reverting or merging a flagged commit sets its flag again.
- **Pull requests from forks:** CircleCI sets `CIRCLE_PR_REPONAME` only for those, and their flags are ignored unless the
  flag says `forks: true`, so a fork's author can't make the pipeline run more than its defaults.
- **Scheduled pipelines** ignore flags: every job without `run_if_flag` runs, and the flag-gated ones stay out. Tag
  and API-triggered pipelines read the flags of the commit they check out, like a push.
- **Adding `run_if_flag`** to a job changes its hash once, so its first pipeline with it runs it again.
- **If it can't tell:** a flag-gated job runs only when `cigen flags` read the subject and found its flag. When
  `cigen flags` fails, or the plan fails after a flag switched jobs on, the setup job continues with
  `.circleci/ungated.yml` (the continued config without the flag-gated jobs, which generation writes beside
  `main.yml`), so every other job runs. Then the setup job and `cigen_gate` both fail with a message saying so: the
  pipeline isn't green as if the flagged jobs had run. Push again or rerun the pipeline to run them. If `ungated.yml`
  isn't committed, the flags still decide which jobs run, but a failed plan has nothing safe to continue with, so the
  setup job fails before continuing: commit it with the rest of `.circleci/`.
- **A message that starts with a blank line** (git removes one unless it's committed with `--cleanup=verbatim`) has
  an empty first line, so no flag is found in it.

### Variants

A flag with two `values` and a `default` picks a value for the jobs that read it as `${{ flags.<name> }}`, in their
steps, environment, image or any other setting:

```yaml
# cigen.yml
provider: circleci
flags:
  cloud: { subject: '[cloud]', values: [home, cloud], default: home }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: make TARGET=${{ flags.cloud }}
```

A commit whose subject contains `[cloud]` builds with `cloud`, and any other with `home`.

- **How it's set:** each variant is a pipeline parameter, `cigen_flag_<name>`, declared as an `enum` of its two values.
  The setup job sets it to the value `cigen flags` picked when it continues the pipeline, so a job only ever gets one of
  the declared words, never text from the commit.
- **Skipping:** the value goes into the hash of every job that reads it, and of the jobs that need one. A pass with one
  value never skips a run with the other, and a job that doesn't read it skips as before.
- **Pull requests from forks** and **scheduled pipelines** always get the `default`. A variant can't take `forks: true`,
  since it can pick what a job builds or deploys. It can't take `effect`, and `run_if_flag` can't name it.
- The values are plain words: letters, digits, `.`, `_` and `-`.

GitHub Actions doesn't read commit flags yet: `flags` or `run_if_flag` in a GitHub config is an error.

## Workflow settings

Everything under `workflows.<name>` other than `jobs`:

| Key                      | What it is                                                                                                                                                                            |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `triggers`               | What starts the workflow: `pushes`, `tags`, `pull_requests`, `schedules` and `manual`. See [triggers](#triggers). CircleCI renders all but `tags` (unreleased, on main).              |
| `github`                 | GitHub workflow keys, such as `on`, `permissions` and `concurrency`.                                                                                                                  |
| `circleci`               | CircleCI workflow keys.                                                                                                                                                               |
| `run_when`               | CircleCI only: conditions on pipeline parameters (`parameter`, `equals`) that decide whether the workflow runs.                                                                       |
| `stage_prefix`           | `true` to name generated jobs after their full id: `build/compile` becomes `build_compile`. By default it's `compile`.                                                                |
| `stage_prefix_separator` | What replaces the slash when `stage_prefix` is on. Default `_`.                                                                                                                       |
| `skip`                   | GitHub only: `in_job` (the default) or `planner`. See [skipping](/docs/skipping/#the-planner). From 0.2.1.                                                                            |
| `planner`                | With `skip: planner`, the runner of the workflow's planner and gate, in place of the top-level `planner:`. See [skipping](/docs/skipping/#the-planners-runner) (unreleased, on main). |
| `runs_on`                | GitHub only: the runner of each job that names none of its own, in place of `ubuntu-latest`. See [jobs](/docs/jobs/#a-workflows-runner) (unreleased, on main).                        |

A GitHub workflow without an `on:` runs on pull requests and on pushes to `main`.

### Triggers

> This section is new (unreleased, on main). In 0.2.1, write each provider's own triggers in its block, such as
> `github: { on: }`.

`triggers:` says what starts a workflow, in a form cigen renders for each provider, so a config doesn't repeat it in every
provider block. Without it, each provider's default applies.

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

- **`pushes`** and **`tags`** select the branches and tags whose pushes start a run, with
  [GitHub's filter patterns](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#filter-pattern-cheat-sheet):
  `*` matches within one `/`-separated part and `**` across them, `?` and `+` make the character or `[...]` before
  them optional or repeated, and `\` makes the next character literal. Patterns are read in order, and the last one
  that matches decides: `!release/old/**` leaves out what `release/**` took in, and a later pattern can take it back.
  A list needs at least one pattern without `!`. With only `pushes`, a tag push starts nothing; with only `tags`, a
  branch push starts nothing.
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
- **`tags`** aren't rendered on CircleCI yet, so they're an error there.

A workflow's settings are part of each of its jobs' hashes, so changing its triggers runs every job once. A workflow
with a gate (on GitHub Actions, one with `skip: planner`; on CircleCI, every workflow) whose triggers leave out pull
requests gets a warning (`gate_without_pull_requests`) naming its gate (`cigen_gate`, or `cigen_gate_<workflow>` when
the provider has several): the check never reports on a pull request, so as a required check it would block every
merge. A workflow no push starts (only `schedules` or `manual`) gets none, and neither does `pushes: ['**']` on
CircleCI, which runs on a pull request's branch too.

## Provider blocks

Anything only one provider understands goes in a `github:` or `circleci:` block: at the top level, in a workflow, or in a
job. When cigen generates for that provider, it merges the block in as if its keys were written beside it, unchanged.
Other providers never see it. On GitHub, the top-level `github:` block is merged into every workflow, and a key the
workflow's own `github:` block sets wins, as a whole value (not merged key by key).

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

> This section is new (unreleased, on main).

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
on its inputs (its skip cache is `actions/cache`), downloads an artifact, or uses one of `actions/cache`, `actions/download-artifact`, `actions/upload-artifact`, `actions/github-script`, `actions/configure-pages`, `actions/deploy-pages` or `actions/setup-node`. cigen
doesn't look inside other actions, so a job whose only JavaScript action is another one (`dorny/paths-filter`,
`actions/setup-python`) gets no step: give its image Node. On GitHub the step is skipped. Without `act:`, it isn't generated. Under `act`, every job runs: the
skip cache is turned off ([skipping](/docs/skipping/)).

## Job ids

Job ids are unique across all workflows: two workflows can't both have a `test` job. Ids starting with `cigen_` (or a
last part that does, like `build/cigen_x`) are reserved for the jobs cigen adds, such as `cigen_gate`. A job in a
subdirectory can name a sibling without its directory: in `build/test`, `needs: [compile]` means `build/compile` when
that job exists.
