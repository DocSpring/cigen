---
title: Making generated GitHub Actions workflows pass actionlint, ShellCheck and zizmor
description:
  ShellCheck's SC2016 and SC2129, zizmor's template-injection, and the env pattern that clears it. Why the fix belongs
  in the generator, once, rather than in each project's YAML.
published: 2026-12-10
draft: false
---

A careful GitHub Actions project lints its workflows. actionlint checks the YAML and the expressions, runs ShellCheck
over every `run:` script, and zizmor looks for security problems such as template injection. When those checks are
required, a workflow that fails them doesn't merge.

That's the bar for a tool that writes workflows for you. If the generated file fails the linters a project already runs,
adopting the tool turns a green lint job red, and the project has to choose between its lint rules and the tool. So
every workflow cigen generates now passes actionlint with ShellCheck and zizmor's `template-injection` check, and a test
in cigen's own CI fails if one stops passing (unreleased, on main).

This post covers what failed, how each finding was fixed, and why the generator is the place to fix it.

## How we found it

Regenerating a real project's CI with cigen 0.4.0, we ran its lint jobs on the result. Its own workflow was clean under
actionlint (with ShellCheck) and zizmor, and both ran as required checks. The generated one failed both, and every
finding was in a step cigen writes, not in the project's own config
([#584](https://github.com/DocSpring/cigen/issues/584)). Running the same tools over all of cigen's example workflows
found 16 ShellCheck findings and the template-injection pattern in three generated steps.

## SC2016: backticks inside single quotes

cigen's planner job passes each job's reason for always running as an argument, and a reason can name a config key in
backticks:

```sh
--always 'lint=`skip: in_job`'
```

ShellCheck's SC2016 sees a backtick inside single quotes and warns that it won't expand. Here that was the intent: the
text is meant literally. But the warning is fair in general, since a backtick in single quotes is more often a mistake
than not, and a project that runs ShellCheck at its default severity sees it.

The fix quotes such a value in double quotes, escaped, so the script says exactly what it means:

```sh
--always "lint=\`skip: in_job\`"
```

A unit test runs each quoted value through `sh` and checks that it comes back unchanged.

## SC2129: one redirect, not six

The services module writes the connection settings for a job's database to `$GITHUB_ENV`. It did that one line at a
time:

```sh
printf '%s\n' "PGHOST=$host" >> "$GITHUB_ENV"
printf '%s\n' "PGPORT=$port" >> "$GITHUB_ENV"
printf '%s\n' "PGUSER=postgres" >> "$GITHUB_ENV"
```

SC2129 is a style finding: several redirects to the same file read better as one group. The services and Ruby modules
now write `$GITHUB_ENV` and `$GITHUB_OUTPUT` once each, in a `{ …; }` block. The rest of the 16 were small ones of the
same kind: `GOFLAGS=''` for SC1007 in the Go module, and in the Playwright module's cleanup step a quoted
`${SUDO:+"$SUDO"}` (SC2086), `grep` without `-q` in a pipe (SC2337) and a glob loop in place of `ls` (SC2012).

## Template injection: values through `env`

GitHub expands a `${{ }}` expression into the script's text before the shell starts. If the value holds shell syntax, it
becomes part of the script. zizmor reports every expression inside `run:` as `template-injection`. For values an
attacker can't set, such as a port number or a cache hit, the finding is informational and low confidence, but zizmor
still exits non-zero, so a required zizmor check fails.

cigen's services step had the pattern:

```yaml
# generated: .github/workflows/ci.yml (before)
- name: Connect to the job's services
  run: |
    host=${{ job.container.id && 'postgres' || '127.0.0.1' }}
    port=${{ job.container.id && '5432' || job.services.postgres.ports['5432'] }}
```

The fix is the one zizmor suggests: pass each value through the step's `env:` and read it as a quoted shell variable.
The expression is still evaluated by GitHub, but its result reaches the script as data, never as code:

```yaml
# generated: .github/workflows/ci.yml
- name: Connect to the job's services
  run: |
    {
      printf '%s\n' "PGHOST=${CIGEN_HOST_0}"
      printf '%s\n' "PGPORT=${CIGEN_PORT_0}"
      printf '%s\n' "PGUSER=postgres"
      printf '%s\n' "PGPASSWORD=postgres"
      printf '%s\n' "PGDATABASE=postgres"
      printf '%s\n' "DATABASE_URL=postgres://postgres:postgres@${CIGEN_HOST_0}:${CIGEN_PORT_0}/postgres"
    } >> "$GITHUB_ENV"
  env:
    CIGEN_HOST_0: ${{ job.container.id && 'postgres' || '127.0.0.1' }}
    CIGEN_PORT_0: ${{ job.container.id && '5432' || job.services.postgres.ports['5432'] }}
```

The same change went into two more steps. The planner's plan step had inlined the merge-queue run ID, a temporary path
and each planned job's cache hit. Those now arrive as `CIGEN_QUEUE_RUN`, the runner's own `$RUNNER_TEMP`, and
`CIGEN_PLANNED_<n>`, numbered by each job's place in the plan, because a job ID can hold a `-` that a variable name
can't. The Playwright module's cleanup step gets its cache-key prefix as `CIGEN_DEBS_PREFIX`, the same string the
restore step uses, so the two keys still match.

## Why fix it in the generator

Every project that adopts cigen gets the same generated steps. Fixed in cigen, the planner, the services step and the
Playwright step are clean in every project at the next `cigen generate`, and nobody has to find the findings first.

The alternative is each project fixing its own copy. A coding agent asked to make the lint job pass will do it: it reads
the findings and edits the YAML. But a generated file isn't the source. The next `cigen generate` writes the steps
again, and the hand edit is gone, or it's flagged as drift if the project checks that the generated files are current.
Each agent's fix is also a little different, and it's reviewed in a diff of generated lines that nobody else reads. Ten
projects means ten fixes of the same three steps, each made once someone's lint failed.

A generator can do something a single project can't: test the fix against every shape of workflow it writes.
[`tests/generated_workflows_lint.rs`](https://github.com/DocSpring/cigen/blob/main/tests/generated_workflows_lint.rs)
runs actionlint with ShellCheck and zizmor over the generated workflows of every example in cigen's repository, with the
versions pinned in its `scripts/tool`, where each download is checked against a SHA-256. It fails on any actionlint
finding and on any zizmor `template-injection`. On the code from before the fix it fails and lists every finding; on the
fixed code it passes. The next change to a module that pastes an expression into a script fails cigen's CI, not yours.

zizmor's other findings are left to the project, on purpose: a workflow with no `permissions:` block or an image given
by tag is a choice in your config, and cigen's [providers docs](/docs/providers/#linting-the-generated-workflows) say
where to set each.

## One error to ignore for now

GitHub runs a service container's `command` and `entrypoint`, and cigen's services module sets them since 0.4.0. The
latest actionlint release doesn't know those keys yet and reports `unexpected key "command" for "services" section`. Its
fix, [rhysd/actionlint#645](https://github.com/rhysd/actionlint/pull/645), is merged but not released. The test allows
exactly that one message and no other, and a unit test checks that other unknown-key errors still fail. The
[providers docs](/docs/providers/#linting-the-generated-workflows) show how to ignore it in your own lint job, with
`-ignore` or in `.github/actionlint.yaml`, until a release includes the fix.

## What it costs

The services, Ruby, Go and Playwright modules' steps changed, so each job that uses one of them runs once after the
upgrade, and can skip again after that. Passing values through `env:` also makes the planner's plan step longer: about
40 bytes more for each planned job. A workflow that uses the planner now fits 151 simple jobs under GitHub's limit on a
workflow file's size, 153 with a merge queue, down from 153 and 155.

## Try it

Run your own lint jobs over the workflows cigen generates for you. [Converting a workflow](/docs/converting/) takes an
existing one to a cigen config, and [`cigen replay`](/docs/replay/) estimates what it would skip on your history before
you change anything.
