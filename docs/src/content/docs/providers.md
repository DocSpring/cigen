---
title: Providers
description: What cigen generates for GitHub Actions and CircleCI, and what each provider doesn't do yet.
---

Set `provider: github`, `provider: circleci`, or `provider: [github, circleci]` to generate both. Each provider runs as
its own binary (`cigen-provider-github`, `cigen-provider-circleci`) and returns files that cigen writes.

## GitHub Actions

`cigen generate` writes one file per workflow: `workflows.ci` becomes `.github/workflows/ci.yml`. Its header names the
config it came from and the command that regenerates it (`cigen generate`, with `--config` for any other config name).

- The workflow's `github:` block supplies the workflow keys (`on`, `permissions`, `concurrency`). A workflow's
  [`triggers:`](/docs/configuration/#triggers) becomes its `on:`. Without either, the workflow
  runs on pull requests, on pushes to `main`, and on merge groups (see [merge queues](/docs/skipping/#merge-queues)).
- Each job gets `runs-on` from its `image`, or runs in a container on `ubuntu-latest` (see [jobs](/docs/jobs/#image)).
- Every job starts with an `actions/checkout` step. Its options come from the job's `checkout:`, with
  `persist-credentials: false` unless `checkout:` sets it: the job's `GITHUB_TOKEN` isn't left in
  `.git/config` for its later steps, which security linters such as zizmor flag (`artipacked`). The planner's checkout
  drops it too; a [sparse planner](/docs/skipping/#a-sparse-planner-checkout)'s hash step passes the run's token to
  cigen only for fetching the files its checkout left out (`CIGEN_CHECKOUT_TOKEN`). A job whose own steps run
  authenticated git against the remote after the checkout (a `git push` of tags
  or commits, fetching private submodules, a `git fetch` of other branches) fails without it, so it keeps the token with
  `persist-credentials: true` in its `checkout:`:

  ```yaml
  # cigen.yml
  provider: github
  workflows:
    release:
      jobs:
        tag_release:
          image: ubuntu-latest
          checkout:
            persist-credentials: true
          steps:
            - run: git tag "v$(cat VERSION)" && git push origin --tags
  ```

- Jobs with `inputs` get the [skip steps](/docs/skipping/), after a step that
  [installs cigen](/docs/skipping/#installing-cigen-on-the-runner).
- A job's `github:` block is merged into the generated job unchanged. The top-level `github:` block is merged into every
  workflow's top level; a key the workflow's own `github:` block sets wins, as a whole value.
- A step that names a command is replaced by the command's steps, with `<< parameters.x >>` filled in (see
  [commands](/docs/steps-and-commands/#commands)).
- A job's `services` become GitHub service containers (see [services](/docs/jobs/#services)).
- A step GitHub can't run, such as CircleCI's `restore_cache`, is an error that names the job and the step.
- Steps keep every key they're given; a key a GitHub step can't have is an error (see
  [other step keys](/docs/steps-and-commands/#other-step-keys)).

### Linting the generated workflows

The steps cigen writes pass actionlint with ShellCheck, and zizmor's `template-injection` check:
a value from a GitHub expression reaches a `run:` script through the step's `env:`, read as `"$VAR"`, never pasted
into the script. cigen's tests run the versions pinned in its `scripts/tool` over every generated example workflow.
zizmor's other findings judge your config, not cigen's steps: a workflow with no `permissions:` (set them in the
workflow's `github:` block), or an `image` given by tag.

One actionlint error is expected. GitHub runs a service container's `command` and `entrypoint`, which the
[services module](/docs/modules/#the-services-module) sets, but actionlint 1.7.12, the latest release, doesn't know them yet and
reports `unexpected key "command" for "services" section`. Its fix,
[rhysd/actionlint#645](https://github.com/rhysd/actionlint/pull/645), is merged but not released. Until a release has
it, ignore that one error in the generated files, with the flag:

```sh
actionlint -ignore 'unexpected key "(command|entrypoint)" for "services" section'
```

or, where actionlint runs from a wrapper, in its config file, scoped to the generated workflows:

```yaml
# fragment
# .github/actionlint.yaml
paths:
  .github/workflows/ci.yml:
    ignore:
      - 'unexpected key "(command|entrypoint)" for "services" section'
```

List each generated workflow that has services under `paths:` (a glob such as `.github/workflows/*.yml` works too, but
covers your own workflows as well). Drop the ignore once you run an actionlint release that includes the fix.

## CircleCI

`cigen generate` writes two files:

- `.circleci/config.yml`: a setup workflow, named `setup`, that hashes each job and continues with the jobs that need to run, using the
  `circleci/continuation` orb (see [skipping on CircleCI](/docs/skipping/#on-circleci)). Enable dynamic config
  ("setup workflows") in the project's settings. Its setup job runs end to end from 0.2.1; in 0.2.0
  it can't, so CircleCI jobs don't skip.
- `.circleci/main.yml`: the jobs and workflows, with a shallow-checkout command, your commands, and each job's services
  as extra Docker images. From 0.2.1, each workflow ends with `cigen_gate` (`cigen_gate_<workflow>` when there are
  several), the one job to make a required check. Each job with `parallelism` and `inputs` gets a `cigen_record_<job>`
  job that records its pass once every container has passed.
- `.circleci/ungated.yml`, with any job waiting for a commit flag: `main.yml` without those jobs, which the setup job
  continues with when it can't tell which flags the commit set ([commit flags](/docs/configuration/#commit-flags)).
  An approval job stays there whenever a job left in waits for it, even one its `triggers:` limit to some pipelines,
  with every `requires` edge to it. Without a plan the setup job can't tell the pipelines apart,
  so the approval holds the job in every pipeline: a failed plan may hold a job on `main` that `main` wouldn't, and
  never runs one without its approval.
- `.circleci/graph.yml`, with any job in another's `after`, any job that restores a need's outputs, or any placed
  job: the job graph the setup job's plan reads.
  CircleCI passes a step's command to bash as one argument, and Linux caps one argument at 128 KiB, so a project of
  about 150 jobs failed with "argument list too long". The plan checks the file's SHA-256 against the one generated
  with the config, so a `graph.yml` that doesn't match runs every job.

Each starts with the header a GitHub workflow has, naming the config and the command that regenerates them (see
[the files cigen owns](/docs/cli/#the-files-cigen-owns)).

Jobs check out with CircleCI's `checkout` step, or with the shallow-checkout command when the top-level `circleci:`
block sets `checkout: { shallow: true }`. The shallow checkout fetches the pipeline's commit (`$CIRCLE_SHA1`) and fails
if it can't check it out, as when the commit was force-pushed away or is deeper than `fetch_options` reach: the branch's
tip would be another commit, and a job that tested or hashed it would report on the wrong code. A tag pipeline fails
the same way when the tag has moved to another commit since the pipeline started. On a branch build, the commit is
checked out on a local branch of the branch's name, as CircleCI's own checkout does (`git checkout --force -B
"$CIRCLE_BRANCH" "$CIRCLE_SHA1"`), so a secret scanner can diff against it and a job can push back to it. A tag build stays detached.

Like CircleCI's own checkout, the shallow checkout writes the SSH host keys of github.com, bitbucket.org and gitlab.com
and, when CircleCI provides one, the project's checkout key (`$CHECKOUT_KEY`), which the repository is set to use. The
host keys are the providers' published ones, written into the command, never scanned. ssh runs in batch mode with strict
host key checking, whatever the image's `ssh_config` says, so a host it doesn't know or a missing key fails the checkout
at once. A remote on another host needs its host key added, with
`circleci: { checkout: { keyscan_* } }` or a step of your own.

A job that reads history sets its own depth with `checkout: { fetch-depth }`, as on GitHub. `fetch-depth: 0` gives the
job CircleCI's full `checkout`. A number above 0 gives the job a shallow checkout of that many commits. Other jobs
check out the project's way. A job's `fetch-depth` is one of its settings, so changing it runs the job once. History
isn't an input, so a job that reads history usually has no `inputs` and runs on every push.

A job's `circleci:` block goes into the generated job: `working_directory`, `shell`, `resource_class`, `parallelism` and
any other CircleCI job key, unchanged.

A `working_directory` in the project's top-level `circleci:` block is the default for every job, and one in a
workflow's `circleci:` block is the default for that workflow's jobs. A job's own value wins, then
its workflow's, then the project's, as with `strict_inputs`. cigen writes the default into each job, and places the
job's inputs by it, so a step that names `~/repo/x` reads the project's `x`:

```yaml
# cigen.yml
provider: circleci
circleci:
  working_directory: ~/repo
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: cd ~/repo/src && make test
```

Before this, the project's value moved where cigen placed `~/` paths but never reached the jobs, which ran in
`~/project`. A workflow's value was dropped. Its `environment` merges with the job's `env:`, and a variable set in both is an
error. `context` and `serial-group` go on the job's entry in the workflow, where CircleCI reads them. A job that leaves
`image` unset can choose its own executor with `machine`, `macos`, `docker` or `executor`; with an `image` or
`services`, cigen writes `docker` itself, and setting one of those too is an error. `steps`, `requires`, `name`,
`matrix`, `filters`, `pre-steps`, `post-steps` and `override-with` are errors that say what to write instead (`filters`
because a job it leaves out never reports to `cigen_gate`), and so is any `type` but `approval`. A `<< pipeline.* >>`
value in any of these keys is hashed per value, as in steps, except one that picks the executor, which makes the job
always run ([skipping on CircleCI](/docs/skipping/#on-circleci)). `parallelism` must be a whole number, not a parameter
or a quoted string: cigen needs the count to record the job's pass and check each container in `cigen_gate`. The
top-level `circleci:` block is merged into the config. A workflow's [`triggers:`](/docs/configuration/#triggers) (all
but `tags`) becomes its `when:` in the continued config. Its `scheduled_pipeline_signal` names the
pipeline value that tells the setup job and `schedules` a pipeline is scheduled, or is `none` for a project connected
through GitLab (see [scheduled runs](/docs/skipping/#scheduled-runs)). Job ids starting with `cigen_` are reserved.
`cigen_install: { job: ... }` is for GitHub Actions only: on CircleCI the setup job and each job download the cigen
release that generated the config.

CircleCI reads YAML 1.1, where an unquoted `yes`, `off`, `1_000`, `1:20`, `0755` or `007` is a boolean or a number,
and `2026-12-04` is a date. The provider writes every string that YAML 1.1 would read as something else in single
quotes (`RUN_SLOW: 'yes'`), so CircleCI sees the string you wrote.

CircleCI 2.1 reads `<<` in any string as the start of a tag such as `<< pipeline.git.branch >>`, so a shell heredoc
(`cat <<EOF`) or here-string (`<<<`) fails the pipeline with "Unclosed '<<' tag". `cigen generate` stops first, names
the job and step, and says to write `\<<`, which CircleCI turns back into `<<`. It checks this whether or not the
`circleci` CLI is installed.

When the `circleci` CLI is on your `PATH`, the provider runs `circleci config validate` on what it generates and fails
if CircleCI rejects it. Without the CLI it skips that check, so a config can generate on one machine and fail on
another. A CLI that can't validate never fails the generate: no network, no token, or the `circleci` agent helper
inside a CircleCI job, which exits without reading the config. It gives a warning
(`CIRCLECI_CLI_COULDNT_VALIDATE`) naming the CLI and what it said, and the configs are written.

### Contexts for some pipelines

An entry of `circleci: { context }` can name the pipelines it's attached in. Write
`{ name, when }`, where `when:` takes the keys of a job's [`triggers:`](/docs/configuration/#triggers) and may only
narrow its workflow's. Here `deploy` gets `signing` on pushes to `main` and on `v*` tags, and `shared` in every
pipeline:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    triggers:
      pushes: ['**']
      tags: ['v*']
    jobs:
      deploy:
        image: cimg/base:current
        inputs: ['src/**']
        circleci:
          context:
            - shared
            - { name: signing, when: { pushes: [main], tags: ['v*'] } }
        steps:
          - run: ./scripts/deploy
```

The job has one entry in the workflow, whose `context:` lists every context. The setup job removes the ones this
pipeline doesn't attach, so `cigen_gate` and the jobs after it wait for one `deploy`. An unknown key in `when:`, a
pipeline the workflow's `triggers:` doesn't run, and `when:` in a workflow without `triggers:` are errors.

The contexts a job was given go into its hash, so a pass with `signing` never skips the job in a pipeline without it,
and the reverse. A branch then doesn't reuse `main`'s pass for `deploy`, since `main`'s pass had `signing`. The jobs that
need `deploy` hash its contexts too. When a context never changes what the job does, add `trust: '<why>'` to its entry,
and cigen leaves it out of the hash. Its name and the reason stay in the job's definition, which `cigen explain` shows.
The reason is your claim: if the context does change the result, a pass from one pipeline skips the job in another.

The setup job writes the contexts it chose into the job's `environment`, as `CIGEN_PIPELINE_CONTEXTS`, and the job's
hash step reads them from there. Only a job with an untrusted context with `when:`, and the jobs after it, get the
variable. An approval after the job gets none, though the jobs behind the approval do (unreleased, on main). An approval
can't have a context with `when:`: that's an error. CircleCI gives a job's `environment` precedence over a context's variables, so a
context can't change the value, and a config that sets the variable itself is an error. If the setup job can't tell
which pipeline it's in (`cigen flags` or the plan fails), it continues without the job and every job that needs it,
and then fails, naming them. mockci records a job's contexts and gives it their variables, but doesn't model who may
use a context.

A job with [`matrix:`](/docs/jobs/#matrix) can't have a context with `when:` yet: that's an error. Write each instance
as a job of its own, or attach the context in every pipeline.

## The plugin protocol

cigen talks to providers over stdin and stdout with length-prefixed Protocol Buffers messages (`proto/plugin.proto` in
the repository). cigen looks for provider binaries in `CIGEN_PLUGIN_DIR` if it's set, then
`/usr/local/lib/cigen/plugins`, then next to its own binary.
