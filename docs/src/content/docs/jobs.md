---
title: Jobs
description: Every key a job accepts, what each provider does with it, and services.
---

A job lives under `workflows.<workflow>.jobs.<id>`, or in its own file at `.cigen/workflows/<workflow>/jobs/<id>.yml`.

```yaml
# cigen.yml
provider: github

services:
  postgres:
    image: postgres:17
    environment:
      POSTGRES_PASSWORD: postgres

workflows:
  ci:
    jobs:
      build:
        image: rust:latest
        inputs: ['src/**', 'Cargo.toml', 'Cargo.lock']
        steps:
          - run: cargo build --locked

      test:
        image: rust:latest
        needs: build
        inputs: ['src/**', 'tests/**', 'Cargo.toml', 'Cargo.lock']
        services: [postgres]
        env:
          DATABASE_URL: postgres://postgres:postgres@postgres:5432/test
        steps:
          - run: cargo test --locked
```

## Keys

| Key                 | What it is                                                                                                                                                                                                                       |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `image`             | Where the job runs. Without one, each provider picks a default: see below.                                                                                                                                                       |
| `steps`             | What the job does. See [steps and commands](/docs/steps-and-commands/).                                                                                                                                                          |
| `needs`             | Jobs that must finish first: one id or a list.                                                                                                                                                                                   |
| `after`             | Jobs that must succeed first, from which the job takes nothing, or `{ jobs, when: finished }` to wait for them whatever their result. See below.                                                                                 |
| `after_all`         | `true`: wait for every other job in the workflow, as if each were in `after`. `finished`: wait for them whatever their result. See below.                                                                                        |
| `gates`             | `false` leaves the job out of every `after_all` job's wait.                                                                                                                                                                      |
| `image_output`      | CircleCI only: the image the job builds and pushes, for other jobs to run in. See below.                                                                                                                                         |
| `inputs`            | What the job's result depends on: globs, or `@group` references. See [inputs](/docs/inputs/).                                                                                                                                    |
| `env`               | Environment variables for every step, as text. Numbers and booleans need 0.2.1.                                                                                                                                                  |
| `services`          | Names from the top-level `services`.                                                                                                                                                                                             |
| `matrix`            | Run the job once per combination of values. See below.                                                                                                                                                                           |
| `packages`          | GitHub only: `rust` or `node` adds a dependency cache restore step.                                                                                                                                                              |
| `checkout`          | GitHub: options for the `actions/checkout` step cigen adds, such as `fetch-depth`. CircleCI reads only `fetch-depth`: `0` is a full `checkout`, and a number above 0 fetches that many commits.                                  |
| `artifacts`         | Outputs handed to the jobs that need it: under the planner on GitHub, and on CircleCI. See [skipping](/docs/skipping/#handing-outputs-on-with-artifacts).                                                                        |
| `toolchains`        | Hash only the lockfiles and pins of the toolchains listed, the job's modules' and those its steps name. See [inputs](/docs/inputs/#toolchains).                                                                                  |
| `always_run`        | `true` runs the job on every push, even when nothing it hashes changed. See below.                                                                                                                                               |
| `strict_inputs`     | `false` sets aside the steps cigen can't read all of, with a warning. Default: the workflow's, else the project's, else `true`. See [inputs](/docs/inputs/#strict_inputs).                                                       |
| `runner_speedups`   | GitHub only: the machine settings cigen applies first thing on a GitHub-hosted Linux runner, changed key by key, or `false` for none. Default: the workflow's, else the project's. See [runner speedups](/docs/runner-speedups/) |
| `local_clone`       | On a self-hosted runner, the folder of mirrors the checkout borrows objects from, changed key by key, or `false` for none. Default: the workflow's, else the project's. See [local clone](/docs/local-clone/)                    |
| `label_env`         | CircleCI only: a mapping from a variable the job's `env` sets to why its value only labels the job's output. The value leaves the job's hash. See [skipping](/docs/skipping/#pipeline-values-that-only-label-output).            |
| `trust_inputs`      | A mapping from a key of the job cigen refuses (`env.HOME`, `defaults.run.working-directory`, `defaults.run.shell`) to why it's covered by the job's inputs. See [inputs](/docs/inputs/#trust_inputs-on-a-job).                   |
| `when_skipped`      | Steps that run in the job's place when it skips. See below.                                                                                                                                                                      |
| `run_if_flag`       | CircleCI only: run the job only when one of these [flags](/docs/configuration/#commit-flags) is set.                                                                                                                             |
| `triggers`          | The pipelines of its workflow the job runs in, in its [`triggers:`](/docs/configuration/#a-jobs-triggers) terms. On GitHub Actions too.                                                                                          |
| `changed_from_main` | CircleCI only: run the job only on branches that change its inputs from `main`. See [changed from main](/docs/configuration/#jobs-for-branches-that-change-something).                                                           |
| `skip`              | `in_job` takes the job out of its workflow's [planner](/docs/skipping/#the-planner). From 0.2.1. `false` says a job without `inputs` [runs every time on purpose](/docs/skipping/#jobs-without-inputs).                          |
| `runner_platform`   | GitHub only: the platform of a `runs-on` cigen can't resolve. See [`image`](#image).                                                                                                                                             |
| `github`            | Job keys passed to GitHub untouched: `timeout-minutes`, `if`, `outputs`, `strategy`, `environment`.                                                                                                                              |
| `circleci`          | Job keys passed to CircleCI untouched: `resource_class`, `parallelism`, `parameters`.                                                                                                                                            |
| `placements`        | CircleCI only: the job's other forms, by placement name, each with its own `needs`, `after`, `steps` or `circleci`. See [placements](/docs/configuration/#placements).                                                           |
| `when_placed`       | CircleCI only: run the job only when the setup job placed a job under one of these placements. See [placements](/docs/configuration/#placements).                                                                                |
| `extends`           | [Templates](#templates) whose settings the job starts from: one name or a list.                                                                                                                                                  |

Any other key is an error that says what to write instead.

The `github:` block may have only the keys GitHub allows on a job with steps: `name`,
`permissions`, `needs`, `if`, `runs-on`, `snapshot`, `environment`, `concurrency`, `outputs`, `env`, `defaults`,
`steps`, `timeout-minutes`, `strategy`, `continue-on-error`, `container`, `services` and `cache-mode`. GitHub refuses a
workflow file with any other job key, failing every job in it, so the config check refuses it first
(`unknown_github_job_key`). A cigen key in the wrong block, such as `github: { checkout: { fetch-depth: 0 } }`, gets
told to move out to the job itself. If GitHub has added a job key cigen doesn't know yet, the error says to open an
issue on cigen. A `needs` there may name the config's jobs, but not the jobs cigen adds, whose names start with
`cigen_` (`cigen_gate_<workflow>`, `cigen_plan`): the gate needs every job, so GitHub would refuse
the workflow for the cycle (`unknown_need`). To run something after the whole workflow passes, require the gate in
branch protection.

A condition (the job's `github: { if: }`, or a step's `if:`) is one whole `${{ }}` or has none. GitHub reads one with
text outside its `${{ }}` (`${{ a }} && ${{ b }}`, `success() || ${{ b }}`) as a non-empty string, which is always
true, so `cigen generate` refuses it: write `${{ a && b }}`, or `a && b`.

## Calling a reusable workflow

A job whose `github:` block has `uses:` calls a [reusable
workflow](https://docs.github.com/en/actions/reference/workflows-and-actions/reusing-workflow-configurations). GitHub
runs no steps in such a job and refuses `runs-on`, so cigen generates only its `github:` keys and `needs`:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      build:
        image: rust:latest
        steps:
          - run: cargo build
      fuzzing:
        needs: [build]
        github:
          uses: ./.github/workflows/fuzzing.yml
          if: github.event_name == 'pull_request'
          with: { rounds: 3 }
          secrets: inherit
```

Its `github:` block may have only the keys GitHub allows on a calling job: `name`, `uses`, `with`, `secrets`,
`strategy`, `needs`, `if`, `concurrency`, `permissions` and `cache-mode`. It can't have `steps`, `inputs`, `image`,
`services`, `env`, `checkout`, `modules`, `artifacts` or `skip`: the config check refuses them (`reusable_caller`).

A caller always runs, and under `skip: planner` so does every job it needs. cigen doesn't hash the reusable workflow's
file or its jobs, so what the caller does can change on any commit: every job that needs a caller, directly or through
other jobs, always runs too, and the planner never plans it.

## `image`

- **GitHub Actions:** a runner label such as `ubuntu-latest`, `macos-15`, `windows-latest` or one of Depot's
  (`depot-ubuntu-24.04`) becomes `runs-on`. Anything else is a container image, and the job runs
  in it on `ubuntu-latest`. A job with no `image` runs on `ubuntu-latest`. A workflow's [`runs_on`](#a-workflows-runner)
  replaces that `ubuntu-latest`.
- **CircleCI:** a Docker image for the job's executor. A job with no `image` runs in `cimg/base`, CircleCI's base image,
  at the tag the cigen release that generated the config pins (the setup job uses the same one). A release that moves
  the tag reruns those jobs once, as every new release does, since a job's hash includes the cigen version. Set `image`
  to choose the tag yourself. To use a machine or macOS executor instead, leave `image` unset and set `machine`, `macos`
  or `executor` in the job's `circleci:` block. cigen's steps keep their state in `/tmp/cigen` even where `TMPDIR`
  points elsewhere, as on macOS.

To choose a GitHub runner for a container job, set `runs-on` in the job's `github:` block: the job still runs in its
`image`, on that runner.

A `runs-on` in the `github:` block can be an expression, such as a repository variable with a fallback. cigen can't tell
which platform such a runner is, so under the [planner](/docs/skipping/#jobs-the-planner-leaves-out) the job runs on
every commit (it might be Windows), and it can't take the [install
job's](/docs/skipping/#installing-cigen-on-the-runner) build. State the platform with `runner_platform`, and cigen
treats the job as it would a label naming it:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    skip: planner
    jobs:
      test:
        github:
          runs-on: ${{ fromJSON(vars.RUNNER || '"ubuntu-latest"') }}
        runner_platform: linux-x64
        inputs: ['src/**']
        steps:
          - run: cargo test
```

It takes `linux`, `macos` or `windows`, optionally with `-x64` or `-arm64`. Without an architecture, the job counts as
able to run a build for its OS on any architecture, and the planner leaves it out (see below). It's part of the job's hash, so changing it reruns the job. In a
GitHub matrix, it fills in only the entries cigen can't resolve.

A label can say the OS but not the architecture: a self-hosted pool (`[self-hosted, linux]`), or a larger runner's own
name, which its owner chose (`ubuntu-24.04-8core`, even `ubuntu-24.04-arm-8core`). cigen reads an architecture only from
GitHub's own image names (`ubuntu-24.04`, `ubuntu-24.04-arm`) and from labels such as `X64` or `ARM64`. For other labels
the planner leaves the job out, and `runner_platform` with an architecture plans it. The stated OS
must be the one the labels say. The job's first step fails it on a runner of another architecture, so a pass from one
architecture never skips it on the other.

What the expression resolves to in each run is hashed too: the planner and the job's hash step both evaluate it
(`${{ toJSON(<expression>) }}`), so a new value for the variable reruns the job, though no file changed. In a cigen
[`matrix:`](#matrix) job, each instance's runner has its own values filled in, and each instance hashes its own.

The planner can only evaluate contexts that are the same in every job (`github`, `vars` and `inputs`), so a runner that
reads GitHub's `matrix`, `needs` or `env` leaves the job out of the planner, and it checks its own pass. A job with a
GitHub `environment` sees that environment's variables in `vars`, in place of the repository's, so its hash step would
evaluate such a runner with other values than the runner was picked with, or than the other jobs. `cigen generate`
refuses a stated runner that reads `vars` when any job whose hash covers it (the job itself, or one that needs it,
directly or through others) has an `environment`, in either skip mode: give it a literal `runs-on`, have it read only
`github` or `inputs`, or move the `environment` off. Its pass is kept per OS and architecture (`runner.os` and
`runner.arch` in its skip key), so a move to another architecture runs it.

A job that checks its own pass hashes what its expression runner resolved to as well, with or without
`runner_platform`. So a variable that moves it from `ubuntu-22.04` to `ubuntu-24.04` reruns it.
Its hash step gets the value through its `env:`, never inside its script. When every job can evaluate the runner alike
(it reads only `github`, `vars` and `inputs`, and no job with an `environment` covers a runner reading `vars`), every
hash step passes it, so the jobs that need it rerun too. A runner reading `needs`, `strategy` or `matrix` can be
evaluated only in its own job. That job publishes the value as a job output, and every job that needs it, directly or
through others, hashes it from there, so they rerun too. The planner runs before that job, so it
leaves those jobs out, and `cigen explain` names the runner. To plan them, give the runner a `runner_platform` and have
it read only `github`, `vars` or `inputs`.

Under the planner a pass is kept per label, not per machine, since the plan looks it up before a runner picks the job
up. So the planner plans a job only when its runner fixes an architecture. These do: a label that
names it (`X64`, `ARM64`, `ubuntu-24.04-arm`, `macos-15-intel`), one of GitHub's hosted labels on its own, or
`runner_platform` with an architecture (`linux-x64`). cigen takes `ubuntu-*` and `windows-*` as x64 unless they end in
`-arm`, since GitHub gives its Arm images their own labels. `macos-latest` doesn't fix one: it moved from Intel to Arm
once. A job on any other runner, such as a self-hosted pool (`[self-hosted, linux]`), a runner group, a larger
runner's own name, `macos-latest` or `runner_platform: linux`, checks its own pass in the job, and `cigen explain`
says why. To plan it, add `X64` or `ARM64` to its labels, the architecture to `runner_platform`, pin the macOS
version (`macos-15`), or map the label in [`runner_labels`](#runner-labels).

The job's first step checks that the runner it got is on the stated platform, and fails the job if not, before it can
record a pass. A container job runs on Linux whatever `runs-on` says, so it can only state `linux` (with or without an
architecture). On an expression runner, cigen can't tell its architecture: without `runner_platform`, the planner
leaves the job out and it checks its own pass. A `runner_platform` on a job whose runner cigen can already tell, or in
a config without GitHub, is an error.

For a container job's other options (`options`, `env`, `ports`, `volumes`, `credentials`), add a `container:` mapping to
its `github:` block: cigen runs the job in `image` with those options. If the mapping names an `image` too, it must be
the same one, or the config check says to keep one. The options are part of the job's hash. The `credentials` don't
reach the lookup of the image's digest, which is anonymous: a private image runs its job every time unless it's pinned
by digest (see [moving image tags](/docs/skipping/#moving-image-tags)).

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        image: golang:1.24
        github:
          container:
            options: --security-opt seccomp=unconfined
        steps:
          - run: go test ./...
```

### Runner labels

`runner_platform` holds one platform for a whole job, so it can't plan the `macos-latest` entry of a matrix that also
runs on Linux and Windows. `runner_labels` in the top-level `github:` block says which platform a label runs on, for
every job and matrix entry on it (unreleased, on main):

```yaml
# cigen.yml
provider: github
github:
  runner_labels:
    macos-latest: macos-arm64
workflows:
  ci:
    skip: planner
    jobs:
      test:
        image: ${{ matrix.os }}
        inputs: ['src/**']
        github:
          strategy:
            matrix:
              os: [ubuntu-latest, macos-latest, windows-latest]
        steps:
          - run: cargo test
```

The planner splits such a matrix into a job per entry where it can (see [jobs the planner leaves out](/docs/skipping/#jobs-the-planner-leaves-out)), and plans the
`macos-latest` part as macOS Arm64, as if it stated `runner_platform: macos-arm64`. So a push that changes nothing
skips it without waiting for a macOS runner. Its first step checks the platform: if GitHub moves `macos-latest` to
another architecture, the job fails before it can record a pass, and no pass is shared between architectures. A change
to `runner_labels` reruns every job, as a change to the rest of the `github:` block does.

A mapping applies only where every run of a job is on that one label, and the label doesn't fix an architecture itself.
A label that isn't mapped, a mapping without an architecture (`macos`), or a matrix that mixes a mapped label with
others leaves the job as it is: it checks its own pass in the job. The mapping takes the values `runner_platform` takes.
A value that isn't one, an OS other than the one a GitHub label names (`macos-latest: linux-arm64`), or an
architecture other than the one a label already fixes (`ubuntu-24.04-arm: linux-x64`) is an error. cigen takes
`runner_labels` out of the `github:` block, so it never reaches the generated workflow.

### A private registry

An image in a private registry needs a login to pull. Write `image` as a mapping with the image's `name` and its
`credentials`:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    jobs:
      test:
        image:
          name: ghcr.io/example/ci:1
          credentials: { username: example-bot, password: $REGISTRY_PASSWORD }
        steps:
          - run: make test
```

- **CircleCI:** the login becomes the image's `auth`.
- **GitHub Actions:** it becomes the container's `credentials`, so the image must be a container image, not a runner
  label. Giving `credentials` in the job's `github: { container }` as well is an error.

The password names a secret, never holds one: `$NAME` or `${NAME}` on CircleCI (set in a context or the project's
settings), one whole `${{ }}` expression on GitHub Actions (`${{ secrets.REGISTRY_PASSWORD }}`). The config is
committed, and so is what cigen generates from it. `credentials` take only `username` and `password`, as a
[service's](#services) do. A login doesn't change what the job runs, so it stays out of the job's hash: adding or
rotating one reruns nothing. The image's digest is looked up with it, when the hash step can read
the password: see [moving image tags](/docs/skipping/#moving-image-tags).

An image [built in the workflow](#images-built-in-the-workflow) takes a login the same way:
`image: { built_by: build_ci, credentials: { ... } }`.

### A workflow's runner

On GitHub Actions, a workflow's `runs_on` (one runner label, or a list a self-hosted runner must all have) is the runner
of each of its jobs that names none of its own, in place of `ubuntu-latest`. A job names its own runner with a runner
label or an expression as its `image`, or a `runs-on` in its `github:` block, and keeps it. A job with no `image` runs
on the workflow's runner, and a job with a container `image` runs that container on it. cigen's own jobs don't: the
planner and the gate run on [`planner: { runs_on }`](/docs/skipping/#the-planners-runner).

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    # The heavy jobs' runner: change it here to move them all.
    runs_on: ubuntu-24.04-arm
    jobs:
      build:
        steps:
          - run: cargo build --release
      test:
        image: rust:latest # runs in rust:latest on ubuntu-24.04-arm
        steps:
          - run: cargo test
      lint:
        image: ubuntu-latest # names its own runner, so it keeps it
        steps:
          - run: cargo clippy
```

The runner goes into the hash of each job that takes it, and only those: changing `runs_on` reruns `build` and `test`
here, never `lint`. Setting it at all reruns them once, even to `ubuntu-latest`. GitHub runs containers only on Linux,
so a macOS or Windows `runs_on` that a container job takes is a config error (`invalid_workflow_runner`), as is one that
looks like a container image, or one in a config without the GitHub provider. With CircleCI as well, its jobs run as if
`runs_on` weren't there, with a `circleci_runs_on` warning.

A `runs_on` can be an expression, like a job's own `runs-on` above: each job that takes it, a container job included,
states its platform with
`runner_platform`, and cigen treats it as it would that job's own expression.

## Images built in the workflow

CircleCI only, so far.

Many projects build their own CI images (a base image with the right Ruby, then a test image built on it) and run most
jobs in them. A build job names the image it pushes with `image_output`. A job runs in that image with
`image: { built_by: <job> }`:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    jobs:
      build_base:
        image: cimg/base:current
        inputs:
          - docker/base/**
          - command: sh scripts/image_tag.sh base
            name: BASE_TAG
            reads: [docker/base/**]
        image_output: { name: example/base, tag: 'base-{BASE_TAG}-{arch}' }
        steps:
          - setup_remote_docker
          - run: docker buildx build --push -t "$CIGEN_IMAGE" docker/base
      build_ci:
        image: cimg/base:current
        needs: [build_base]
        inputs: ['docker/ci/**']
        image_output: { name: example/ci, tag: 'ci-{hash}' }
        steps:
          - setup_remote_docker
          - run: docker buildx build --push -t "$CIGEN_IMAGE" docker/ci
      test:
        image: { built_by: build_ci }
        inputs: ['src/**']
        steps:
          - run: make test
```

Each build's context is its Dockerfile's directory, and cigen hashes every file in it:

```dockerfile title="docker/base/Dockerfile"
FROM ruby:3.4
```

```dockerfile title="docker/ci/Dockerfile"
FROM ruby:3.4
RUN gem install bundler
```

A `tag` holds letters, digits, `_`, `.` and `-`, and these placeholders:

- `{hash}` is the build job's cigen hash. It covers the job's inputs, its steps and its needs' hashes, so a change to a
  parent image's build (`build_base` above) gives the child (`build_ci`) a new tag.
- `{NAME}` is the output of the build job's [command input](/docs/inputs/) named `NAME`, less one trailing newline. Use
  it when your project already computes its image tags with a script that your Dockerfiles' `FROM` lines and local tools
  use too. The tag is then exactly the script's.
- `{arch}` is `amd64`, or `arm64` when the build job's `resource_class` is an Arm one.

How it runs:

- **The setup job fills in the tag.** Its plan hashes the build job and runs the command inputs. Then it writes the full
  reference into the config it continues with, as the image of each job that runs in it and as `$CIGEN_IMAGE` for the
  build job's steps. The committed config holds a placeholder tag, so it doesn't change with every Dockerfile edit.
- **A job that runs in the image waits for its build**, as if the build job were in its [`after`](#after). Its hash
  covers the build job's, so a new tag reruns it and the same tag lets it skip.
- **A build that passed skips**, like any job, even while a job that runs in its image runs. That job pulls the image
  the build pushed before.
- **A build with a [`run_if_flag`](/docs/configuration/#commit-flags) gates the jobs in its image too.** Each must
  wait for the same flags, or `cigen generate` refuses it: with the build left out after a
  change, nothing would push the tag the job pulls.
- **A tag the plan can't fill in fails the setup job.** That happens when a command input fails or prints something a
  tag can't hold. No job then runs in an image nobody pushed.
- **Under a sparse planner checkout, each command input says what it reads.** With `planner: { checkout: sparse }`,
  the plan runs the tag script in a checkout without most of the project, so `cigen generate` asks for `reads:` on
  every command input, as globs (`reads: [docker/base/**, versions/**]`). Those folders join the checkout and the job's
  file inputs. See [command inputs](/docs/inputs/#command-inputs).

A tag made only of `{NAME}` is only as good as the script behind it: the script's output must change whenever anything
the build reads changes, or the build skips with a stale image. `{hash}` covers the build job's inputs and steps for
you. A child image whose Dockerfile starts `FROM` its parent gets the parent's reference from its own tag script (the
same script the parent's tag comes from), or from a build argument its steps pass.

Two build jobs that would push one reference (the same `name` and a tag without `{hash}` that comes out the same) are
an error. `cigen generate` warns when a job runs on one architecture in an image built on the other.

The exception is the same build in two workflows. `built_by` stays inside a workflow, so a
second workflow whose jobs run in the same image needs its own build jobs. They may push the same reference when each
is the same job as the other workflow's: the whole definition as expanded, with only the id and the workflow
different. The jobs each one needs and the build of its own image must be the same in turn. Write them with one
template or Starlark function and a prefix on the ids. Each workflow then builds the image, or finds it already
pushed, before its own jobs run in it. Any difference (an env var, a step, a build argument, a job one of them needs)
is still the error: two images under one tag would let a job skip on a pass made with the other image.

If your registry deletes old images while the build job's pass is still recorded, the build skips and the jobs that run
in its image fail to pull. Run a pipeline with the `skip_cache` parameter set to `true`: every job runs, the build
included.

A build job must be one cigen can hash, since its tag needs the hash step: `cigen generate` refuses one that always
runs (`always_run`, or a line cigen can't read with strict reading off) and names why. `docker buildx build --push`
and `docker build` followed by `docker push "$CIGEN_IMAGE"` are both read.

`built_by` must name another job of the same workflow that has `image_output`. To pull from a private registry, add
`credentials` beside it (see [a private registry](#a-private-registry)). A build job can't be a `matrix` job,
since every instance would push the same tag.

## `needs`

`needs` takes one job id or a list. Each entry names a job in the config, which means every instance of a
[`matrix:`](#matrix) job, or one instance by the name it's generated as (`build-amd64`). A job
can't need itself. Generated jobs keep the dependencies.

In a matrix job, an entry can read the job's own matrix, so each instance waits only for its pair:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        matrix:
          arch: [amd64, arm64]
        steps:
          - run: make ARCH=${{ matrix.arch }}
      test:
        image: cimg/base:current
        matrix:
          arch: [amd64, arm64]
        needs: ['build-${{ matrix.arch }}']
        steps:
          - run: make test ARCH=${{ matrix.arch }}
```

`test-amd64` requires `build-amd64`, and `test-arm64` requires `build-arm64`. Each instance's name must be a job or an
instance (an `arch` that `build` doesn't have is an error), and a job without a `matrix:` can't read one in its `needs`.
A value that job names can't hold is cleaned as instance names are: with `arch: ['3.2']`, the entry names `build-3_2`.
The same goes for `after`, which can't name an instance the entry's `needs` already wait for. A job whose id is also
another job's instance name (a matrix job `build-amd64` beside `build`'s instance) is an error, since a need on that
name could mean either.

Each instance's hash includes only the instances it waits for: a change that reruns `build-arm64`
reruns `test-arm64`, and `test-amd64` still skips. A job that needs all of `build` (`needs: [build]`) includes every
instance, so it reruns when any one of them does.

A job's hash includes the hashes of the jobs it needs, so it runs again whenever one of them
would (see [inputs](/docs/inputs/)). A job that a matrix runs in several stages (`- { stage: us }`, `- { stage: eu }`,
with `stage_prefix` on) is needed stage by stage: a job in the `us` stage needs `us_build`, and a job in a stage `build`
has no instance in (an approval in `review`) needs every instance. A job in a workflow stage that `needs` another
stage needs every job in that stage, as generated, and hashes them like the jobs it names itself.

## `after`

`after` takes job ids like `needs`, for jobs that must succeed first but give the job nothing it uses: no outputs,
artifacts, caches or workspace. The job waits for them as it waits for `needs`, and its hash includes their hashes, so
it still runs again whenever one of them would. A job can't have the same id in both.

The difference shows under the planner (`skip: planner` on GitHub, and every skipping CircleCI pipeline). There a job
that runs makes every job it needs run too, even one that passed with the same hash, because a skipped job leaves
nothing behind. A job in its `after` that passed still skips. Here `build` needs the end-to-end tests, and is ordered
after the unit-test shards only so that it doesn't start when they fail:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    skip: planner
    jobs:
      unit:
        matrix:
          shard: ['1', '2', '3', '4']
        inputs: ['src/**', 'tests/**']
        steps:
          - run: ./test.sh ${{ matrix.shard }}
      e2e:
        inputs: ['src/**', 'e2e/**']
        steps:
          - run: ./e2e.sh
      build:
        needs: [e2e]
        after: [unit]
        inputs: ['frontend/**']
        steps:
          - run: ./build.sh
```

A change that only `e2e` reads runs `e2e` and `build`, and the four shards skip. With `unit` in `needs`, they'd run as
well. A change to a shard's inputs still runs that shard and `build`. `build` runs only when each `after` job succeeded
or was planned to skip: a failed or cancelled one, or one GitHub skipped because something it needs failed, holds
`build` back, and `cigen_gate` fails. The same holds for a job the planner leaves out (one without `inputs`, say):
it waits for `cigen_plan` too, to read whether a planned `after` job was planned to skip. In a workflow without the
planner every job starts and checks its own pass, so `after` works like `needs`.

`cigen generate`, `cigen plan` and `cigen validate` refuse an `after` edge (`after_consumed`) across which they can see
the job take something, one matrix instance at a time, and say to move the job to `needs`:

- a read of `needs.<job>` (or `needs['<job>']`, or the whole `needs` context, such as `toJSON(needs)`) anywhere in the
  job: steps, `env`, `if`, a step's `with`, the job's `outputs`, or a reusable workflow call's `with:` and `secrets:`;
- an `actions/download-artifact` step when the `after` job, or a job it needs that the job doesn't need itself
  (directly or not), uploads an artifact it could download (by name; a download with no name, or with a `pattern`,
  matches any; a `pattern` isn't matched against names): those jobs skip along with the `after` job;
- an `actions/cache` restore whose key, or a `restore-keys` prefix, could find a key the `after` job, or such a job
  upstream of it, saves (CircleCI's
  `restore_cache` looks every key up as a prefix). Keys are compared as text, with each expression compared as written:
  two different expressions, or an expression against plain text, count as a match. A restore with
  `fail-on-cache-miss: true`, or whose `cache-hit` the job reads, is refused when the `after` job saves any cache;
- the `cigen_install` job, whose `cigen-bin` artifact every skipping job downloads;
- on CircleCI, `attach_workspace` when the `after` job, or such a job upstream of it, persists to the workspace.

A job that downloads artifacts without an `after` of its own can still reach an uploader only across another job's
`after`: `report` needs `lint`, `lint` has `build` in its `after`, and `report` downloads what `build` uploads. The
planner runs `build` whenever `report` runs, as if `report` needed it, so the download finds the artifact. The uploader counts unless both names are plain text and differ. Any action other than
`actions/upload-artifact` may upload anything, and so may a step cigen expands. On the download side, any action
but `actions/checkout`, `actions/setup-*`, `actions/cache` and `actions/upload-artifact` may download anything (a
wrapper around `actions/download-artifact`), and so may a step cigen expands. A download in a script
(`gh run download`) goes unseen.

One cache is let through on CircleCI: a note that only the `after` job's
[`when_skipped`](#when_skipped) stand-in saves, under a key that ends on `{{ .Environment.CIRCLE_WORKFLOW_ID }}`,
with at most plain text after it. The stand-in runs exactly when the job skips, so the dependent finds the note when the
job skipped and nothing when it ran. The key must hold the workflow's id, which is new on every run of the workflow:
a pipeline's id and number stay the same when a workflow is rerun, so a rerun where the job runs would find the note an
earlier attempt saved. Nothing may follow the id but plain text, since `restore_cache` looks keys up as a prefix. And
no other save may match the key: not the job's own steps, and not another job. Anything else is refused as above.

They also refuse a CircleCI approval job (`type: approval`) upstream of the `after` job, as its need or further up, that
the job doesn't need itself (`after_approval`): when the job runs and the `after` job skips, the approval would be left
out with it, and the job would run unapproved. Add the approval to the job's `needs`, or move the `after` job to
`needs`. An approval in `after` itself still holds the job back: it's never left out while the job runs.

An `after` job that never skips on a pass (it has no inputs, for example) may have an approval upstream. The plan never leaves that approval out because the `after` job skipped. A pipeline whose `triggers:` leave out
the `after` job and its approval runs the job without them, and so does one where `changed_from_main` leaves them out.
In any other pipeline the job waits for the `after` job, and so for the approval. An approval in `after` that the
pipeline leaves out doesn't hold the job back either.

What cigen can't see stays your responsibility: a reusable workflow's own steps, an action that caches or downloads
inside itself (`Swatinem/rust-cache` with a shared key, a remote build cache), or a script that fetches another job's
artifacts through the API. If `build` does take something from a job in its `after`, that job can skip while `build`
runs and leave nothing new, so `build` fails, or reads what the job's earlier pass left behind. Because the `after` job
stays in `build`'s hash, a change to it always runs `build` again: a missed dependency shows up as a failure, never as a
pass reused without it.

### `after_all`

`after_all: true` makes a job wait for every other job in its workflow, as if each were in its `after`. It suits the jobs that should wait for the whole of CI: a deploy, an approval, an image push, or a notice that
the run passed. The list stays right as CI jobs come and go, and a job the plan skips drops out of the wait, as from
any `after`.

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    jobs:
      lint:
        steps: [{ run: ./lint }]
      test:
        steps: [{ run: ./test }]
      notify:
        gates: false
        after: [test]
        steps: [{ run: ./notify }]
      hold:
        circleci: { type: approval }
        after_all: true
      deploy:
        needs: [hold]
        after_all: true
        steps: [{ run: ./deploy }]
      smoke:
        needs: [deploy]
        steps: [{ run: ./smoke }]
```

Here `hold` and `deploy` each wait for `lint` and `test`. `after_all` leaves out:

- jobs with `gates: false`, which only report on the run (`notify`). It covers only the job that sets it: a job that
  needs `notify` is still waited for, unless it sets `gates: false` too;
- CircleCI approval jobs, and other `after_all` jobs (`deploy` waits for `hold` only because it needs it);
- [`when_placed`](/docs/configuration/#placements) jobs, which pipelines that place nothing leave out;
- jobs that wait for this one, directly or through others (`smoke`), which would make a cycle;
- jobs the job already has in `needs` or `after`.

A matrix job counts with every instance. The added jobs are hashed like any `after` job, so a change to a CI job runs an
`after_all` job again. `cigen explain <job>` lists them under "After", each marked "added by `after_all`". The checks
on `after` apply to each added job too: when one fails, the error says `after_all` added the job, and suggests
`gates: false` or `after_all: true` on it.

`cigen generate` and `cigen validate` warn about an `after_all` job left with nothing to wait for
(`after_all_waits_for_nothing`), and about `gates: false` in a workflow with no `after_all` job, where it does
nothing (`gates_false_unseen`).

### Waiting whatever the result

`after_all: finished` waits for the same jobs whatever their result: passed, failed or skipped.
It suits a job that reports on the run, such as one that posts the failed jobs to a chat channel or pings a heartbeat
monitor, which has to run after a failure too. `after: { jobs: [test, lint], when: finished }` does the same for the
jobs it names.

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
      test:
        inputs: ['src/**']
        steps: [{ run: ./test }]
      report_failures:
        after_all: finished
        triggers: { schedules: [nightly] }
        steps: [{ run: ./report-failures }]
```

On CircleCI each job it waits for is in its `requires` with the `terminal` status. On GitHub Actions its `if:` is
`!cancelled()`, with the job's own `github: { if }` after it, so cancelling the run cancels it too.

- **It always runs:** it reports on this run, so a pass from an earlier one says nothing. It can't have `inputs`,
  `skip` or `changed_from_main`. A job it waits for that skipped on its pass counts as finished.
- **It never gates:** no `after_all` job or gate waits for it (`gates: false`; `gates: true` is an error). Its
  success stands in for nothing: a job that failed still fails the workflow and the gate.
- **Nothing may depend on it:** a job with it in `needs` or `after` would run after a failure too, so it's an error
  (`invalid_finished_wait`).

## `always_run`

`always_run: true` runs a job on every push, even one whose inputs haven't changed since it last passed: a deploy, a
smoke test against a live service, a job that reads something cigen can't hash. The job never skips on a pass and
never records one.

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      build:
        inputs: ['src/**']
        steps:
          - run: ./build.sh
      smoke:
        always_run: true
        needs: [build]
        inputs: ['smoke/**']
        steps:
          - run: ./smoke.sh
      report:
        needs: [smoke]
        inputs: ['report/**']
        steps:
          - run: ./report.sh
```

`always_run` isn't in the job's hash, so turning it on or off changes nothing else: `report`, which needs `smoke`,
still skips when its own hash and `smoke`'s are unchanged. A job with no `inputs` already runs on every push, and makes
every job that needs it run too; `always_run` with `inputs` runs only the job itself. So `cigen validate` refuses
`always_run` on a job without `inputs` (`misplaced_always_run`), and on a step: a job skips its steps together, so a
step that must run every time goes in a job of its own with `always_run: true`.

It means "never skip on an unchanged hash", not "run after a failure", as GitHub's `always()` does. If a job it needs
fails, the job doesn't run, as without `always_run`.

Under `skip: in_job`, a job it needs that passed before skips its own steps and uploads nothing, so an `always_run`
job that downloads that job's artifacts (`actions/download-artifact`) finds none on every push after the first, and
fails. A job that takes a need's artifacts needs [`skip: planner`](/docs/skipping/#the-planner), which runs the job it
needs with it, as below.

Turning `always_run` off again lets the job skip on a pass recorded at the same hash before it was turned on: its
hash hasn't changed. If it failed at that hash while `always_run` was on (on something cigen doesn't hash), that older
pass still counts, as any pass does until its hash changes.

**Under the planner, every job it `needs` runs too, on every push.** A job that runs makes the jobs it needs run, as a
skipped job leaves nothing behind (see [`after`](#after)), so above, with `skip: planner`, `build` runs on every push
because `smoke` does. If the job takes nothing from a job it waits for, put that job in its `after` instead of its
`needs`: it then skips when it passed before. The planner leaves an `always_run` job out of the plan (`cigen plan`
gives the reason "it sets `always_run`"), and on CircleCI the setup job never looks it up, so the continued config
always keeps it.

## `when_skipped`

`when_skipped:` gives a job steps that run in its place when it skips. Some
outside services expect a report from a job on every commit, such as a coverage service or a deployment tracker: when
cigen skips the job because it passed at the same hash, the report never comes, and the service waits for it or marks
the commit incomplete. The stand-in sends it.

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    skip: planner
    jobs:
      test:
        inputs: ['src/**', 'tests/**']
        steps:
          - run: ./test.sh --coverage
          - run: ./upload-coverage.sh
        when_skipped:
          checkout: true
          steps:
            - run: ./upload-coverage.sh --carry-forward
```

Under the [planner](/docs/skipping/#the-planner), the steps run in a job of their own, `cigen_skipped_test`, which
waits only for `cigen_plan` and runs exactly when the plan skips `test`, on `main` after a merge queue too. The job's
own `if` holds for it as well: a job that runs only on a push has a stand-in that runs only on a push. It runs on the
job's runner and container, with its `env`, `environment`, `permissions`, `defaults`, `timeout-minutes`,
`continue-on-error` and GitHub's own matrix (`strategy`, so a stand-in that reads `matrix` runs once for each
instance), but not its services or outputs. With `checkout: true` it checks the repository out first; by default it
has no checkout, as most stand-ins only post a status. The gate needs it: a stand-in that fails fails the gate, unless
the job sets `continue-on-error`, which the stand-in takes too, and a stand-in that skipped while the plan skipped its
job fails the gate unless the job's own `if` was false. It never records a pass and saves nothing, and its steps
aren't in the job's hash, so changing them doesn't run the job.

Under `skip: in_job`, and for any job the planner leaves to check its own pass (a self-hosted Windows job, or one
whose runner is an expression cigen can't resolve; `cigen plan` says why), the steps run in the job itself, after its
own steps, only when it skipped on a pass.

The stand-in's steps can read why the job skipped from two variables, such as for a service that
accepts "no new results" with a reason:

- `CIGEN_SKIPPED_HASH`: the job's hash for this commit.
- `CIGEN_SKIPPED_PASSED_SHA`: the commit whose run passed at that hash, which the skip reuses. It comes from the
  [pass store](/docs/skipping/)'s record, or from the pass marker in the Actions cache (the plan restores it only for
  a job with a stand-in), or it's this commit when a merge group's pass of it is reused. It's empty when that commit
  isn't known: a pass recorded by an earlier cigen, a job that saves its outputs as its own pass record
  (`artifacts:`), or a marker that couldn't be restored. An empty value never changes whether the job skips. It's
  the commit the passing run checked out: on a `pull_request` run, GitHub's test merge commit
  (`refs/pull/<n>/merge`), not the pull request's head.

On CircleCI, the stand-in is a job of its own too, `cigen_skipped_test`, which the setup job adds in the job's place
when it skips the job on its pass. A job that waits for the skipped job (one with it in `after`) waits for the stand-in
instead, so a job that finishes a report runs after the skip is reported. That job can read a note the stand-in saves
to the cache under the workflow's id ([`after`](#after) says which keys hold). The stand-in has the job's executor (its
image without services, its `resource_class` and the rest of its `circleci:` block), its environment and its
`context`, in one container. The gate checks it, so a stand-in that fails fails the gate. It runs only when the plan
skips the job on its pass. A pipeline whose plan fails, or that runs every job (`skip_cache`), runs the job and no
stand-in. So does a pipeline that leaves the job out for another reason (its `triggers:`, an unset commit flag). The two
variables below aren't set on CircleCI.

A job whose `env:` is one expression (`env: ${{ fromJSON(vars.JOB_ENV) }}`) can't take two more variables, so its
stand-in's steps get them instead. `cigen generate` refuses a stand-in step whose own `env:` is one expression: write
it as a mapping.

```yaml
# fragment
when_skipped:
  steps:
    - run: report-tool finalize --empty-reason "inputs unchanged ($CIGEN_SKIPPED_HASH, as $CIGEN_SKIPPED_PASSED_SHA)"
```

**The stand-in has the job's secrets.** It runs with the job's environment and secrets on every commit where the job
skips, pull requests included, so it needs the same care as the job: whatever the job could do with them, its
stand-in can.

`cigen validate` refuses a stand-in (`invalid_when_skipped`) on a job that never skips (one with no `inputs`, or with
`always_run`), one with no steps, and one that reads the `needs` context, reads a step of the job's own
(`steps.<id>` that no stand-in step sets), downloads artifacts (`actions/download-artifact` or `gh run download`) or
uses a local action, whose steps cigen can't check (the job didn't run, and the stand-in waits for no job but the
planner). It checks the stand-in's steps, the commands they call, and the job keys the stand-in takes (`env`, `if`,
`runs-on` and the rest), in any case, so `${{ NEEDS.build.result }}` is refused too. It holds the stand-in's steps to
the same step checks as the job's own (no `always_run` on a step, no artifact named as cigen's own). A `trust_inputs` on a stand-in's step
is an error: cigen never reads those steps for what the job depends on. `cigen explain <job>` names the job that runs
the stand-in, and the planner's summary names it beside each job the plan skips.

## Templates

When several jobs share settings, but not every job in the workflow does, put the settings in a template and have each
of those jobs `extends` it:

```yaml
# cigen.yml
provider: github
templates:
  rails:
    image: ruby:3.4
    env: { RAILS_ENV: test, DATABASE_URL: postgres://localhost/test }
    inputs: ['app/**', 'Gemfile.lock']
  system:
    env: { HEADLESS: '1' }
    inputs: ['spec/system/**']
    github: { timeout-minutes: 30 }
workflows:
  ci:
    jobs:
      unit:
        extends: rails
        inputs: ['spec/models/**']
        steps:
          - run: bundle exec rspec spec/models
      browser:
        extends: [rails, system]
        env: { HEADLESS: '0' }
        steps:
          - run: bundle exec rspec spec/system
```

Define a template under the top-level `templates:`, or as its own file, `.cigen/templates/<name>.yml`. The templates
merge in the order the job lists them, and then the job's own settings go on top:

| Key                                                            | How it merges                                                                                                                                          |
| -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `env`, `github`, `circleci`, `checkout`                        | By key: a later template's value, or the job's, replaces an earlier one's, whole.                                                                      |
| `image`, `runner_platform`, `always_run`, `skip`, `toolchains` | Replaced by a later template's value, or the job's.                                                                                                    |
| `inputs`, `services`, `after`                                  | Joined, never replaced: dropping a template's input would let a job skip when a file it depends on changed.                                            |
| `modules`, `artifacts`                                         | Set in one place only, a template or the job. Their order and entries both matter, so no merge is right for every job: setting them twice is an error. |

When a template or the job writes `inputs` as `{ include, exclude }`, they join as that form:
the includes join in order, then the excludes, so a template's excludes leave files out of the job's own inputs, and a
job that extends a template can still leave files out. A template's exclude (`**/*.md`) applies to the job's own
includes too, so `cigen validate` warns when it removes a file one of them names (`docs/**`), naming the template, the
exclude and one of the files: the job doesn't hash those files, so it would skip when only they change. Narrow the
exclude, or move it into the jobs that want it.

A map or list left empty (`env:` with nothing under it, `env: {}` or `inputs: []`) adds nothing, so it keeps what the
templates set. An entry left empty inside a map (`github: { timeout-minutes: }`) is an error, in a job or a template,
and so is an empty `image`, `runner_platform`, `always_run` or `skip` (`skip:`, `skip: ~`) in a template or a job that
extends one. A job can't clear a setting its templates give it: set the value it should have (`''` for empty text), or
move the setting out of the template, into the jobs that want it. `needs`, `matrix`, `steps` and
`run_if_flag` stay in each job, and a template that has one is an error. A template can't `extends` another: list both
in the job. An empty template is an error, and one that no job extends is a warning (`unused_template`). A service or
input group a template names but the config doesn't define is reported at the template, in its file.

A job is merged before it's checked, hashed or generated, so it's exactly as if it had written every setting itself.
Changing a template reruns the jobs that extend it, and no other. `cigen explain <job>` lists each setting its
templates touched, where it came from, and the value it replaced.

## Services

Define each service once at the top level with an `image` (and optionally `environment`), then name it in the jobs that
use it.

```yaml
# cigen.yml
provider: github

services:
  postgres:
    image: postgres:17
    environment:
      POSTGRES_PASSWORD: postgres

workflows:
  ci:
    jobs:
      test:
        image: ruby:3.4
        services: [postgres]
        steps:
          - run: bundle exec rspec
```

- **GitHub Actions:** each service becomes a service container. `environment` becomes `env`, and `ports`, `volumes`,
  `options`, `credentials`, `command` and `entrypoint`, the last two each a string (`command: server /data`), pass
  through. A container job (like `test` above) reaches the service by its name
  (`postgres`); a job that runs on the runner itself needs `ports`, and reaches it on `localhost`.
- **CircleCI:** each service becomes an extra Docker image in the job's executor, with its `credentials` as the
  image's `auth`, and its `command` and `entrypoint` (a string or a list) as the image's.

`credentials` (`{ username, password }`, for an image in a private registry) are checked as the
[`services` module](/docs/modules/#the-services-module) checks them: only those two keys, and a password that names a
secret, `${{ secrets.NAME }}` on GitHub Actions or `$NAME` on CircleCI, never the password itself.

A service a job names is part of that job's [hash](/docs/inputs/#derived-inputs), so changing its image, `command` or
`entrypoint` reruns the job.

A `.star` file can register a service with `cigen.service(name, **keys)`, so its image can come
from a version file the project's other tools read: see [Starlark](/docs/starlark/#hashing).

On GitHub, a step that restarts Docker stops a job's service containers for the rest of the job, since GitHub starts
them before the first step and never restarts them. `cigen validate` warns about the runner-speedup action that does
this (`docker_restart_stops_services`): see the [`services` module](/docs/modules/#the-services-module).

From 0.2.1, every name in a job's `services` must be defined under the top-level `services`,
and `cigen validate` reports one that isn't. The [`services` module](/docs/modules/#the-services-module), also new in
0.2.1, defines Postgres, Redis and MySQL services for you.

## `matrix`

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        inputs: ['src/**']
        matrix:
          toolchain: [stable, beta]
        steps:
          - run: cargo +${{ matrix.toolchain }} test
```

Each combination becomes its own job, named after the job and its values: `test-stable` and `test-beta`. A job name
keeps only letters, digits, `-` and `_`, the characters both GitHub and CircleCI accept, so any other character in a
value becomes `_`: `toolchain: ["1.90"]` gives `test-1_90`. Two combinations that would get the same name are an error,
and so is a name that doesn't start with a letter.

GitHub refuses a workflow with a job ID of 100 characters or more, which a row with several long values can reach. cigen
shortens such a name to at most 85 characters: its first 74 characters, then `-` and a hash of the
whole name. `test---no-default-features_--features_native-tls-vendored-aarch64-linux-android-build_--lib_--bins_--tests-cross-ubuntu-latest` (126 characters) becomes `test---no-default-features_--features_native-tls-vendored-aarch64-linux-an-05f3020044`. The same
values always give the same name, and `needs:` entries that name an instance get it too. To choose a readable name
instead, give an entry `job_name_suffix`, which replaces the values in its name:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        inputs: ['src/**']
        matrix:
          - target: aarch64-linux-android
            features: --no-default-features --features native-tls
            job_name_suffix: android-tls
          - target: x86_64-unknown-linux-gnu
            features: --all-features
            job_name_suffix: linux
        steps:
          - run: cargo test --target ${{ matrix.target }} ${{ matrix.features }}
```

These instances are `test-android-tls` and `test-linux`. `job_name` replaces the job's own name in the same way.
`cigen generate` fails on a job ID GitHub would refuse that cigen doesn't shorten: a job without a matrix whose name is
too long, or a [`when_skipped`](#when_skipped) stand-in (`cigen_skipped_<job>`) whose name passes the limit.

`exclude` drops combinations: each entry removes every combination whose keys all have the
values it gives, as GitHub's `strategy.matrix.exclude` does, but compared by the value's text exactly (GitHub ignores
case). Quote a number with a fraction, as in the matrix (`'26.8'`).

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        matrix:
          store: [postgres, sqlite]
          clickhouse: ['25.12.5', '26.8.34']
          exclude:
            - { store: postgres, clickhouse: '26.8.34' }
        steps:
          - run: sh scripts/test.sh ${{ matrix.store }} ${{ matrix.clickhouse }}
```

That gives three jobs, without `test-26_8_34-postgres`; the others keep their names and skip as before. An entry must
name only keys and values the matrix has, so a misspelt one is an error rather than excluding nothing, and so are an
empty entry and an `exclude` that leaves no combination. `include` isn't supported: list every combination as an
entry instead (`matrix: [{ store: sqlite, clickhouse: '25.12.5' }, …]`), or split the job.

On CircleCI, `settings` gives some instances settings of their own. Each entry's `for` picks
instances as an `exclude` entry does. Its `run_if_flag` makes them wait for a [commit flag](/docs/configuration/#commit-flags),
and its `circleci:` keys go over the job's own `circleci:` block:

```yaml
# cigen.yml
provider: circleci
flags:
  weekly: { parameter: weekly }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        matrix:
          arch: [amd64, arm64]
          settings:
            - for: { arch: arm64 }
              run_if_flag: weekly
              circleci: { resource_class: arm.medium }
        steps:
          - run: make ARCH=${{ matrix.arch }}
```

`build-amd64` runs on every commit. `build-arm64` runs only when `weekly` is set, on the `arm.medium` resource class.
An instance keeps its name and its hash whether its flag is set or not, so a pass recorded in one pipeline is reused
in the next. The rule on `needs` holds instance by instance: a `test-arm64` that needs `build-arm64` must wait for
`weekly` too, in its own matrix's `settings`, while `test-amd64` needs nothing more. Two entries can't both set
`run_if_flag`, or the same `circleci` key, on one instance, and a job with a `run_if_flag` of its own can't have one
in `settings` too.

An entry's `circleci:` keys are part of its instances' hashes, as the job's own are, so adding or changing them reruns
those instances once. A `${{ matrix.<key> }}` in one of their values gets the instance's value. An entry that matches
only combinations `exclude` removes is an error, since it would set nothing.

Each job gets its values wherever the job says `${{ matrix.<key> }}`: its steps, module parameters, `image`, `env`,
`inputs`, `services` and provider blocks. With the [rust module](/docs/modules/),
`- rust: { toolchain: '${{ matrix.toolchain }}' }` installs each instance's toolchain. A module checks each value as it
checks a literal one, so `toolchain: [stable, "be ta"]` is a config error at the module.

Inside an expression, `matrix.<key>` becomes the value as a literal, so conditions work as they would with a provider
matrix: `if: matrix.target != ''` (GitHub reads an `if:` as an expression without `${{ }}`) becomes
`if: 'aarch64' != ''` in that instance, and `${{ matrix.os == 'linux' }}` becomes `${{ 'linux' == 'linux' }}`. A value
keeps its YAML type: `experimental: [true, false]` gives `if: ${{ !matrix.experimental }}` a boolean to negate, and a
string such as `'true'` stays a string. A number with a fraction is an error, since YAML reads `3.10` as 3.1: quote it.
So is any other plain value YAML reads as something else (`0x10` and `+5` as numbers, `True` as `true`, `~` or an
empty value as nothing), and a value with `${{` or `}}` in it.

A condition that's constant once the value is in is folded, as GitHub would read it. A step
whose condition is always true loses its `if:`, and a step whose condition is always false isn't in that instance at
all, so actionlint, which rejects a constant condition, passes on the generated workflow. Each instance then hashes
only the steps it runs. Only string literals, `true`, `false`, `==`, `!=`, `!`, `&&`, `||` and parentheses fold, and
`==` ignores case, as GitHub's does (`'Ring' == 'ring'` is true). A condition that still reads a context (`github`,
`env`, `steps`), calls a function or compares numbers stays as written. The job's own `github: { if: }` loses its
`if:` when always true. When always false it stays, so the job is still there for the jobs that need it and for the
gate.

Where GitHub's workflow schema reads a boolean or a number, a whole `${{ matrix.<key> }}` goes in with its YAML type:
the `github:` block's `continue-on-error`, `timeout-minutes`, `strategy: { fail-fast, max-parallel }`,
`concurrency: { cancel-in-progress }` and `environment: { deployment }`, and a step's `continue-on-error`,
`timeout-minutes`, `background` and `wait-all`. With `xfail: [false, true]`,
`github: { continue-on-error: ${{ matrix.xfail }} }` generates `continue-on-error: false` in one instance and `true` in
the other. Before, it was the text `'false'`, and GitHub refused the whole workflow file ("Unexpected value 'false'").
A value with other text around it, a string value, and anything elsewhere (the job's `env`, `name`, `runs-on`,
`concurrency: { group }`, an action's `with:` inputs, `run:`) go in as text, as GitHub reads them. A number with a
fraction must be quoted in `matrix:` (YAML reads `3.10` as 3.1), so it is always text.

A condition is a step's `if:` or the job's `github: { if: }`. In one, write the whole condition without `${{ }}`
(`if: matrix.os == 'linux'`), or put all of it inside one (`if: ${{ matrix.os == 'linux' }}`). A
`${{ matrix.<key> }}` with other text around it (`if: ${{ matrix.os }} == 'linux'`) is an error: spliced in, the value
would become part of the expression's code. Any other key named `if`, such as an action's input, is text.

A [command](/docs/steps-and-commands/#commands) whose steps read the matrix gets each instance's values too: the
instance runs the command's steps in place of the reference. A command with parameters can't be given them that way, so
one that declares parameters and reads the matrix, in its steps or a parameter's default, is an error; have the job
pass the value in as a parameter (`- build: { target: '${{ matrix.target }}' }`) instead. A key the matrix doesn't have
is an error, and so is a read other than `matrix.<key>` (`toJSON(matrix)`, `matrix['os']`): each instance is generated
as its own job with no provider matrix, so a `matrix` read left in it would read nothing.

Each instance [skips](/docs/skipping/) on its own. Its hash step passes its entry to `cigen hash --matrix`, which
hashes the job as that instance runs it, so changing one entry's value (`beta` to `nightly`) reruns that entry alone,
and a change every instance runs (a step, an input) reruns them all. A job can't have both a cigen `matrix:` and a
GitHub `strategy`.

GitHub's own matrix also works, passed through the `github:` block (`github: { strategy: { matrix: … } }`), with
`${{ matrix.x }}` in the steps. Every entry runs the same job definition, so the generated hash step passes the entry
to `cigen hash --matrix`, and each entry gets its own hash and pass marker: an entry that failed never reuses another
entry's pass. Under [`skip: planner`](/docs/skipping/#jobs-the-planner-leaves-out) the planner also skips the whole job
on one pass for all its entries.
