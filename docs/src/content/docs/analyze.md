---
title: Analyze CI
description: cigen analyze reports the CI best practices a repository has and misses, with the exact edits that fix each one.
---

`cigen analyze` is a linter for CI best practices: not for syntax or formatting, but for the speed, cost and safety
habits a careful team adds one at a time. It reads a repository's CI (GitHub Actions workflows today), whether or not
the repository uses cigen. It reports each finding with:

- the evidence: the file, the line and what was found;
- the edits that fix it, as structured operations and a unified diff;
- a prompt for a coding agent, for fixes that need judgment;
- the command to run afterwards to check the fix.

Coding agents are its first readers. An agent runs `cigen analyze --format json`, applies the findings it may apply
on its own, and reports the rest.

```sh
cigen analyze                      # findings, grouped by category
cigen analyze --format json        # the same, for an agent
cigen analyze --rule setup-cache   # one rule
cigen analyze --fix-safe           # apply every high-confidence edit that keeps assurance
```

It reads files only: no network, no API calls, nothing changed unless `--fix` or `--fix-safe` asks (and only a `pin`
edit, applied by them, uses the network).

## Rules

Each rule is a data file in the cigen repository (`analyze/rules/<id>.yml`), with fixtures that must fire and fixtures
that must stay quiet. The rules today:

| Rule                      | Finds                                                                                  | Confidence | Credit                                                                   |
| ------------------------- | -------------------------------------------------------------------------------------- | ---------- | ------------------------------------------------------------------------ |
| `pr-concurrency-cancel`   | a pull request workflow with no group that cancels superseded runs, so they keep going | high       |                                                                          |
| `setup-cache`             | `actions/setup-node` or `actions/setup-python` without its `cache` option              | low        |                                                                          |
| `pin-actions`             | an action named by a tag or branch, which its owner can move                           | high       |                                                                          |
| `pin-reusable-workflows`  | a job calling another repository's reusable workflow by a tag or branch                | high       |                                                                          |
| `job-timeout`             | a job without `timeout-minutes` (the default is six hours)                             | low        |                                                                          |
| `service-health-interval` | a service container whose health check runs more than once a second, all job long      | low        |                                                                          |
| `short-jobs`              | two jobs on one runner, each one short command billed a whole minute                   | low        | [Daniel Lockyer](https://x.com/DanielLockyer/status/2117279086875701528) |
| `single-core-tests`       | a test or build command told to use one worker on a multi-core runner                  | low        | [Daniel Lockyer](https://x.com/DanielLockyer/status/2122715245927973261) |
| `hosted-runner-free-disk` | `jlumbroso/free-disk-space` on a GitHub-hosted Linux runner that has 90 GB free        | low        |                                                                          |

`pr-concurrency-cancel` reads `pull_request` and `pull_request_target` alike. A group with
`cancel-in-progress` absent or `false` fires; one set by an expression stays quiet. A group written as a plain string
gets a prompt only, since turning it into a block takes more than one edit. `setup-cache` reads the steps of a local
composite action the job uses (`uses: ./.github/actions/setup`), one level deep, and stays quiet when one caches, or
when cigen can't read its `action.yml`. `short-jobs` reads each job's files only: a job whose
only work is one single-line `run:` after a checkout and a setup action, with no matrix, services or reusable
workflow, and a command that names no test, build, install or deploy, fires when another such job shares its runner and
`if:` and neither needs the other. It can't see run times, so it gives a prompt to check them first. `single-core-tests`
fires only on a flag that forces one worker (`--runInBand`, `--maxWorkers=1`,
`--workers=1`, `-j1`, `--test-threads=1`, pytest's `-n 0`, go test's `-p 1`), never on a default, and gives a prompt:
some suites run one at a time on purpose, so the agent checks why before removing it.
`hosted-runner-free-disk` (unreleased, on main) fires on the action in a job that may run on `ubuntu-latest`,
`ubuntu-24.04`, `ubuntu-24.04-arm` or another of GitHub's standard Linux labels, read through `${{ matrix.<key> }}`. In
December 2026 those runners started with 91 GB free or more, and the action took 108 to 163 seconds to free 31 GB more
([measured](https://github.com/cigen-dev/free-disk-probe)). Its prompt has the agent log the job's free space in a
trial run before removing the step. It stays quiet on self-hosted and larger runners, which can have far less disk.

Every finding says whether cigen does the practice out of the box (`"cigen": "generates"`, in the CI it generates) or
can only recommend it (`"recommends"`).

**Confidence** says whether an agent may apply a finding's edits without judgment. `high` edits fix exactly what was
found: a rule is `high` only when at least 20 of its findings on real repositories, read by hand, were at least 90%
right. `low` edits are a starting point: `job-timeout` proposes 30 minutes, which may be too short for a slow job,
and `setup-cache` can't tell how much a job installs. `service-health-interval` has no edits: a short interval is
often meant to start the job sooner, and an agent should pick the fix (an interval of 2s or more, or a fast start
interval) by reading the job.
**Assurance** says whether the fix runs fewer checks (`lower`);
a person decides those. `--fix-safe` applies only `high` confidence edits that keep assurance (`same`).

A finding with no edits is always `low`: an agent has only its prompt to go on. The JSON's `workflows` lists the
files read, `skipped_rules` the rules that need data cigen doesn't read yet (git or run history), `unreadable` the
workflow files it couldn't read or parse (with `--fail-on-new` they fail the run), and `unplaced` the files whose
lines it couldn't place, whose findings carry no edits.

## The JSON report

```json
{
  "cigen": "<version>",
  "schema": 1,
  "providers": ["github"],
  "rules": [
    "job-timeout",
    "pin-actions",
    "pin-reusable-workflows",
    "pr-concurrency-cancel",
    "service-health-interval",
    "setup-cache"
  ],
  "workflows": [".github/workflows/ci.yml"],
  "skipped_rules": [],
  "unreadable": [],
  "unplaced": [],
  "findings": [
    {
      "id": "setup-cache:6312e8ad72c67734",
      "rule": "setup-cache",
      "version": 3,
      "title": "Cache dependencies in the setup action",
      "category": "cache",
      "cigen": "generates",
      "impact": "high",
      "detection": "static",
      "confidence": "low",
      "assurance": "same",
      "evidence": [
        {
          "file": ".github/workflows/ci.yml",
          "line": 10,
          "job": "test",
          "step": 1,
          "uses": "actions/setup-node@v4",
          "text": "The setup action restores no dependency cache, so every run downloads them again."
        }
      ],
      "edits": [
        {
          "op": "set",
          "file": ".github/workflows/ci.yml",
          "path": ["jobs", "test", "steps", 1, "with", "cache"],
          "value": "npm"
        }
      ],
      "diff": "--- a/.github/workflows/ci.yml\n+++ b/.github/workflows/ci.yml\n...",
      "prompt": "Turn on the setup action's dependency cache ...",
      "why": "...",
      "verify": [
        {
          "args": [
            "cigen",
            "analyze",
            "--finding",
            "setup-cache:6312e8ad72c67734"
          ],
          "command": "cigen analyze --finding setup-cache:6312e8ad72c67734",
          "expect": "no_findings"
        }
      ],
      "references": [
        "https://github.com/actions/setup-node#caching-global-packages-data"
      ],
      "new": true
    }
  ]
}
```

- `id` is the rule and a fingerprint of where it fired: the file, the job, the step's kind (its action without the
  ref, or its `run` text) and which of the job's steps of that kind it is. It holds no line number or step index, so it
  survives moved lines and inserted steps, and no text from the repository, so it's safe in a shell. The baseline
  names findings by it.
- `evidence` names the file, the line, and the job, step index and action where there is one. Its `text` and the
  finding's `title`, `why` and `prompt` are the rule's own words: no text from the repository is put into them.
- `edits` are `set` (a key, adding it and any missing parent mappings), `remove` (a key, and its parent mapping if it
  empties) and `pin` (a `uses:` pinned to the commit its ref names now, resolved over the network by `--fix`). cigen
  edits whole lines and keeps comments, then checks each edit: the edited file must parse to exactly the original with
  that one change, so an edit can't touch a block scalar, a neighbouring step or an anchor's other uses. A finding
  whose edits can't all be placed and checked (a flow mapping like `with: { a: 1 }`, a file with CRLF line endings, a
  workflow cigen generated) has empty `edits`, and its `prompt` says what to do.
- `diff` shows the edits cigen can apply without the network (every edit but a pin).
- `generated_from`, only on a finding in a workflow cigen generated, is the config its header names (`.cigen`,
  `cigen.yml`). It's the repository's text: cigen keeps it only when it's a relative path (letters, digits, `.`, `_`,
  `-` and `/`, no `..` or `.git`, no part starting with `-`, at most 255 bytes), and writes `null` otherwise. The prompt
  refers to it by name and never includes it.
- `verify` is the command that checks the fix, as an argument list to run without a shell (`args`) and as one
  quoted line (`command`). `cigen analyze --finding <id>` reports nothing once the finding is fixed.
- `credit`, only on a finding whose rule came from someone outside cigen, names them: `name`,
  `url` (where they made the point) and sometimes a `note`. The rules table's Credit column names them too.
- `schema` changes whenever a field an agent reads changes or goes away. A new optional field (`credit`) leaves it
  as it is: an agent that doesn't know the field can ignore it.

## Fixing

`cigen analyze --fix <id>` applies one finding's edits (repeat `--fix` for more), and `--fix-safe` applies every new
finding whose rule is high confidence and keeps assurance. Every fix is placed before any file is written; a finding
that can't be fixed (its pin can't resolve, its edits no longer place) is reported on stderr, the others still apply,
and the command exits 1. Each finding's `verify` then checks its fix.

A pin resolves the action's ref with the same requests `cigen hash` uses, and keeps the ref as a comment:

```yaml
# fragment
- uses: actions/checkout@0123456789abcdef0123456789abcdef01234567 # v4
```

## The baseline

A project can accept findings it doesn't want to fix: `cigen analyze --write-baseline` writes every current finding to
`.cigen/analyze-baseline.yml`, and later runs mark only the others as `new`. `--fail-on-new` exits 1 when there's a new
finding, for a CI job. `--write-baseline --prune` drops entries no finding matches any more, of the rules that ran (so
`--rule` prunes only that rule's); it reads every workflow, so it can't be combined with `--path` or `--finding`. Each
entry keeps its rule's `version`, so a rule whose logic changes reports its findings as new once. Add a `reason:` to an
entry to say why it's accepted; rewriting the baseline keeps it.

## Running it on a schedule

This is optional, and most projects don't need it: running `cigen analyze` when you upgrade cigen finds the same new
suggestions. But the rules grow with each release, so a project that has fixed or accepted every finding can check for
new ones now and then, with a workflow of its own. Installed fresh each time, cigen is the latest release, and
`--fail-on-new` fails the run only when there's a finding the baseline doesn't accept; the log lists it.

```yaml
# fragment
# .github/workflows/analyze.yml
name: cigen analyze
on:
  schedule:
    - cron: '0 6 * * 1'
  workflow_dispatch:
permissions:
  contents: read
jobs:
  analyze:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@<sha>
        with:
          persist-credentials: false
      - run: curl -fsSL https://cigen.dev/install.sh | sh
      - run: '"$HOME/.local/bin/cigen" analyze --fail-on-new'
```

## Limits

- Only GitHub Actions workflows are read, from the files on disk (not git's index). A file is unreadable when it's a
  symlink or not a regular file, over 1 MiB, not UTF-8, more than one YAML document, has a job id GitHub would refuse,
  or has a name with a hidden character (a control character, a bidi override, a zero-width character, a line
  separator, or another character a terminal draws as nothing, such as a Hangul filler or a variation selector); its
  rules don't run, and `unreadable` says why. The text report escapes such characters wherever the
  repository's text appears, and the JSON writes them as `\uXXXX` escapes. CircleCI comes later.
- A workflow cigen generated (its `DO NOT EDIT` header) gets findings but no edits: an edit there is overwritten, so
  the prompt says to change the config the finding's `generated_from` names and regenerate.
- `--fix`, `--fix-safe` and `--write-baseline` replace a file by writing a new one beside it and renaming it over, so
  they need a writable directory: a writable file in a read-only directory can't be changed. The new file keeps the
  old one's mode, and its owner only where the user may set it (as root); a new baseline gets the umask's default.
- Rules that need git history (job skipping, path filters) or run history (sharding, merge queues) aren't built yet.
- A few workflow layouts GitHub accepts are stricter for cigen's position parser (a flow sequence whose `]` sits at
  its key's indent). Rules still run on them, but their findings point at line 1 and carry no edits.

## Contributing a rule

Rules are data, so most rules are a pull request with one YAML file and its fixtures. The format, the facts a rule can
read and the review checklist are in
[`analyze/CONTRIBUTING.md`](https://github.com/DocSpring/cigen/blob/main/analyze/CONTRIBUTING.md).
