---
title: Convert existing workflows
description:
  Map hand-written GitHub Actions workflows onto cigen, with which module replaces which setup, paths filters as inputs,
  the gate as the one required check, and the pitfalls real conversions hit.
---

This page is the reference for converting a repository's existing GitHub Actions workflows to cigen: what each part of a
hand-written workflow becomes. [Set up](/docs/setup/) is the order to do it in. Everything here works in cigen 0.4.0.

## An example

Take a Ruby app with two hand-written workflows, a linter and a test suite with Postgres and Redis. The project has
these files:

```ruby title="Gemfile"
source 'https://rubygems.org'
gem 'rspec'
gem 'rubocop', group: :development
```

```text title="Gemfile.lock"
GEM
  remote: https://rubygems.org/
  specs:
    rspec (3.13.0)
    rubocop (1.69.0)

DEPENDENCIES
  rspec
  rubocop
```

```text title=".ruby-version"
3.4.1
```

```yaml title=".github/workflows/lint.yml"
name: Lint
on:
  push:
    branches: [main]
    paths: ['**.rb', 'Gemfile.lock', '.rubocop.yml']
  pull_request:
    paths: ['**.rb', 'Gemfile.lock', '.rubocop.yml']
jobs:
  rubocop:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@<sha>
      - uses: ruby/setup-ruby@<sha>
        with:
          bundler-cache: true
      - run: bundle exec rubocop
```

```yaml title=".github/workflows/test.yml"
name: Test
on:
  push:
    branches: [main]
  pull_request:
jobs:
  rspec:
    runs-on: ubuntu-latest
    services:
      postgres:
        image: postgres:17
        env:
          POSTGRES_PASSWORD: postgres
        ports: ['5432:5432']
        options: >-
          --health-cmd pg_isready --health-interval 10s --health-timeout 5s --health-retries 5
      redis:
        image: redis:7.4
        ports: ['6379:6379']
    env:
      DATABASE_URL: postgres://postgres:postgres@localhost:5432/app_test
      REDIS_URL: redis://localhost:6379/0
    steps:
      - uses: actions/checkout@<sha>
      - uses: ruby/setup-ruby@<sha>
        with:
          bundler-cache: true
      - run: bundle exec rake db:create db:schema:load
      - run: bundle exec rspec
```

As one cigen workflow:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    skip: planner
    github:
      on:
        push: { branches: [main] }
        pull_request: {}
    jobs:
      rubocop:
        modules:
          - ruby: { only: [default, development] }
        inputs: ['*.rb', '.rubocop.yml']
        steps:
          - run: bundle exec rubocop
      rspec:
        modules:
          - ruby
          - services: { postgres: '17', redis: '7.4' }
        inputs:
          ['app/**', 'config/**', 'db/**', 'lib/**', 'spec/**', '/Rakefile']
        env: { RAILS_ENV: test }
        steps:
          - run: bundle exec rake db:create db:schema:load
          - run: bundle exec rspec
```

`cigen generate` writes `.github/workflows/ci.yml` and the scripts its steps run in `.github/cigen/`. Commit both, and
delete `lint.yml` and `test.yml` yourself: cigen never deletes a file it didn't write. The sections below go through
each part.

## Jobs

Each hand-written job becomes a job under one cigen workflow. Two jobs in two workflows can be two jobs in one, so they
share one planner and one gate.

| In a hand-written workflow                                          | In cigen                                                                                                            |
| ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| a job's key                                                         | the job's key                                                                                                       |
| `runs-on: ubuntu-latest` (or another runner label)                  | `image: ubuntu-latest`, or nothing for `ubuntu-latest` ([`image`](/docs/jobs/#image))                               |
| `container: rust:1.91`                                              | `image: rust:1.91`                                                                                                  |
| `needs:`                                                            | `needs:`, hashed: a change that reruns a needed job reruns this one                                                 |
| `strategy.matrix`                                                   | [`matrix`](/docs/jobs/#matrix), or the GitHub matrix in the job's `github:` block (planned as one unit)             |
| `env:`                                                              | `env:`                                                                                                              |
| `services:`                                                         | the `services` module for Postgres, Redis and MySQL; top-level [`services`](/docs/jobs/#services) for anything else |
| `steps:`                                                            | `steps:`, minus the checkout and the setup a module does                                                            |
| `name`, `if`, `timeout-minutes`, `permissions`, `continue-on-error` | the job's `github:` block, passed through as written                                                                |
| the workflow's `on`, `concurrency`, `permissions`, `env`            | the workflow's `github:` block                                                                                      |

cigen adds the checkout to every job, so drop `actions/checkout` steps. A workflow's
[`triggers:`](/docs/configuration/#triggers) can replace `github: { on: }`.

Keep workflows that don't run on pushes and pull requests (releases, schedules, issue bots) as they are, unless you want
them in cigen too.

## Setup steps become modules

A module replaces the setup a job repeats, pins the actions it uses to commits, and adds the files that setup depends on
to the job's inputs ([modules](/docs/modules/)).

| Hand-written setup                                                                                      | Module                                                                                                                          |
| ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `ruby/setup-ruby` with `bundler-cache`, or `bundle install` with an `actions/cache` step                | [`ruby`](/docs/modules/#the-ruby-module); `BUNDLE_WITHOUT`, `BUNDLE_WITH` and `BUNDLE_ONLY` become `without`, `with` and `only` |
| `actions/setup-node` with `cache`, `pnpm/action-setup`, then `npm ci`, `pnpm install` or `yarn install` | [`node`](/docs/modules/#the-node-module)                                                                                        |
| `dtolnay/rust-toolchain` or `rustup`, and `Swatinem/rust-cache`                                         | [`rust`](/docs/modules/#the-rust-module)                                                                                        |
| `npx playwright install --with-deps` and a cache of the browsers                                        | [`playwright`](/docs/modules/#the-playwright-module), after `node`                                                              |
| `services:` blocks for Postgres, Redis or MySQL, with health checks and connection variables            | [`services`](/docs/modules/#the-services-module)                                                                                |
| `actions/cache` steps for any of the above                                                              | nothing: the module caches                                                                                                      |

Setup no module covers (system packages, a tool installed with `curl`) stays as steps. A step that must run before a
module, such as `apt-get install` of a library a gem compiles against, goes before a `- modules: all` step, which puts
the modules' steps there ([where module steps go](/docs/modules/#where-module-steps-go)):

```yaml
# fragment
steps:
  - run: sudo apt-get update && sudo apt-get install -y libidn11-dev
  - modules: all
  - run: bundle exec rspec
```

A composite action other workflows still use (a release workflow you didn't convert) can stay: name it in
`uses: ./.github/actions/<name>`, and its files are part of the job's hash.

## Paths filters become inputs

A paths filter decides whether a whole workflow starts. In cigen each job lists the files its result depends on in
`inputs`, and a job whose inputs already passed skips ([inputs](/docs/inputs/)). Move each filter's globs into the
inputs of the jobs it guarded, and take the filter off the trigger.

Under the planner, the filter has to go. A workflow that doesn't start runs no `cigen_gate`, so a required check on the
gate would wait forever on a pull request the filter left out. The same goes for a job-level filter step, such as
`dorny/paths-filter` feeding later jobs' `if:`: the job's inputs do that job, per job.

GitHub's filter patterns and cigen's globs read `*` differently:

| GitHub paths filter                   | cigen input                                              | Matches                                                                                                                         |
| ------------------------------------- | -------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `'*.rb'`                              | `'/*.rb'`                                                | `.rb` files at the root only                                                                                                    |
| `'**.rb'` or `'**/*.rb'`              | `'*.rb'`                                                 | `.rb` files at any depth                                                                                                        |
| `'docs/**'`                           | `'docs/**'` or `'/docs'`                                 | everything under `docs/`                                                                                                        |
| `'docs/**'` then `'!docs/archive/**'` | `{ include: ['docs/**'], exclude: ['docs/archive/**'] }` | everything under `docs/` but `docs/archive/`: see [excludes](/docs/inputs/#excludes). In 0.2.2 and earlier, keep the wider glob |

A glob with no `/` matches at any depth in cigen, as in `.gitignore`, and a leading `/` anchors it to the root
([inputs](/docs/inputs/#inputs)). A wider glob only means the job runs more often, never that it skips when it
shouldn't.

You don't need to list everything a filter would have to: cigen adds the lockfile, the toolchain pins, the scripts the
steps name and the job's own definition itself ([derived inputs](/docs/inputs/#derived-inputs)). `cigen explain <job>`
shows what a job's hash covers, file by file.

## The gate is the one required check

With `skip: planner`, cigen adds `cigen_gate`, which runs last, needs every job, and fails when a job failed or didn't
run when it should have ([the planner](/docs/skipping/#the-planner)). In branch protection, require `cigen_gate`
(`cigen_gate_<workflow>` when several workflows use the planner) in place of each job's check. A job that skips shows as
skipped in the checks list, and the gate passes for it. A project that already requires one check, such as an old gate
job's, can give the gate that name with `planner: { gate_name }` (unreleased, on main) and change nothing in branch
protection ([a required check's name](/docs/skipping/#a-required-checks-name)).

Merge the old workflows' required checks into the gate before you delete them: a required check that no workflow reports
any more blocks every pull request.

Drop the old gate job as well, if the project has one: a job that `needs` every job and checks their results
(`re-actors/alls-green` over `toJSON(needs)`) always runs, and the planner runs every job a running job needs, so with it
nothing skips. `cigen validate` warns about it (`needs_force_runs`)
([skipping](/docs/skipping/#jobs-that-make-planned-jobs-run)).

## Pitfalls

These come from converting real projects' CI.

- **Commit `.github/cigen/`.** The generated steps run the scripts in it, so a commit with only the workflows fails at
  "Install cigen" ([install](/docs/install/)).
- **The repository's own formatters and linters see cigen's files.** A formatter that checks YAML or shell reformats the
  generated workflows and `.github/cigen/*.sh`: exclude them from it, as you would any generated file. In 0.2.2 and
  earlier the scripts have no shebang, so `shellcheck` reports them too (SC2148); from 0.3.0 they start with `#!/bin/sh`
  and pass it.
- **In 0.2.2 and earlier, a tool that walks the whole checkout sees cigen's runner state.** On the runner, they write
  `.cigen/cache/` and `.cigen/skip-cache/` into the checkout, so a formatter that checks every JSON file finds
  `.cigen/cache/file-hashes.json`, and a check for untracked files (`git status --porcelain`) fails. With those
  versions, add `/.cigen` to the tool's ignore list; if the project keeps its config in `.cigen/`, ignore
  `.cigen/cache/` and `.cigen/skip-cache/` instead, so the config is still checked. From 0.3.0, cigen keeps that state
  outside the checkout, in `$RUNNER_TEMP/cigen` and `~/.cache/cigen`
  ([#318](https://github.com/DocSpring/cigen/issues/318)).
- **An app config that sets the database password overrides the module's.** The `services` module sets `PGHOST`,
  `PGPORT`, `PGUSER` and `PGPASSWORD`, which libpq reads only for settings the app leaves unset. A `config/database.yml`
  with `password: <%= ENV['DB_PASS'] %>` passes an empty password when `DB_PASS` isn't set, and the connection fails
  with "no password supplied". Set the app's own variables in the job's `env:` (`DB_USER: postgres`,
  `DB_PASS: postgres`), or leave the key out of the app's config when it's unset.
- **`DATABASE_URL` names the `postgres` database.** The module's `DATABASE_URL` points at the server's default database,
  and in Rails it overrides the database name in `database.yml`: `rails db:drop` fails with "cannot drop the currently
  open database", and parallel test workers (each with its own numbered database) all share one. Set
  `database_url: false` on the module for those jobs; the `PG*` variables stay.
- **`REDIS_URL` does the same to parallel workers' Redis databases.** In 0.2.2 and earlier the module has no way to
  leave `REDIS_URL` out, so a job whose workers each pick their own Redis database uses a top-level
  [service](/docs/jobs/#services) on the default port instead. From 0.3.0, give the service as a mapping with
  `variables: false` (and `port: default` for a suite that connects to `localhost:6379` itself):
  `redis: { version: '7', variables: false, port: default }`.
- **A service version from a matrix needs its own name in 0.2.2 and earlier.** A `services` module version that comes
  from a cigen `matrix` value needs `name:` with the matrix value in it (`name: 'postgres_${{ matrix.postgres }}'`);
  without it the error says another service already has the name. From 0.3.0, a module's service belongs to its job, so
  each entry runs its own version as `postgres` with no `name:`.

```yaml
# fragment
modules:
  - ruby
  - services: { postgres: '17', database_url: false }
env:
  DB_USER: postgres
  DB_PASS: postgres
```

## Check the conversion

`cigen validate` lists every problem with the config at once, and [`cigen plan`](/docs/cli/#locally) shows what the
planner would do with each job and why. [`cigen replay`](/docs/replay/) estimates from the repository's history how many
job runs would have skipped. Push to a branch and compare the jobs that run with the old workflows' before you delete
them, and read the generated workflow once: it's plain YAML, and it's what GitHub runs.
