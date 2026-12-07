---
title: Analyze CI
description: cigen analyze reports the CI best practices a repository has and misses, with the exact edits that fix each one.
---

`cigen analyze` is a linter for CI best practices: not for syntax or formatting, but for the speed, cost and safety
habits a careful team adds one at a time. It reads a repository's CI (GitHub Actions workflows today), whether or not
the repository uses cigen, and reports each finding with:

- the evidence: the file, the line and what was found;
- the edits that fix it, as structured operations and a unified diff;
- a prompt for a coding agent, for fixes that need judgment;
- the commands to run afterwards to check the fix.

Coding agents are its first readers. An agent runs `cigen analyze --format json`, applies the findings it may apply
on its own, and reports the rest.

```sh
cigen analyze                      # findings, grouped by category
cigen analyze --format json        # the same, for an agent
cigen analyze --rule setup-cache   # one rule
cigen analyze --fix-safe           # apply every high-confidence edit that keeps assurance
```

It reads files only: no network, no API calls, nothing changed unless `--fix` or `--fix-safe` asks.

## Rules

Each rule is a data file in the cigen repository (`analyze/rules/<id>.yml`), with fixtures that must fire and fixtures
that must stay quiet. The rules today:

| Rule                    | Finds                                                                            | Confidence |
| ----------------------- | -------------------------------------------------------------------------------- | ---------- |
| `pr-concurrency-cancel` | a pull request workflow with no concurrency group, so superseded runs keep going | high       |
| `setup-cache`           | `actions/setup-node` or `actions/setup-python` without its `cache` option        | high       |
| `pin-actions`           | an action named by a tag or branch, which its owner can move                     | high       |
| `job-timeout`           | a job without `timeout-minutes` (the default is six hours)                       | low        |
| `checkout-depth`        | `fetch-depth: 0` in a job where nothing seems to read history                    | low        |

Every finding says whether cigen does the practice out of the box (`"cigen": "generates"`, in the CI it generates) or
can only recommend it (`"recommends"`).

**Confidence** says whether an agent may apply a finding's edits without judgment. `high` edits fix exactly what was
found. `low` edits are a starting point: `job-timeout` proposes 30 minutes, which may be too short for a slow job, and
`checkout-depth` can't see a script that reads history. **Assurance** says whether the fix runs fewer checks (`lower`);
a person decides those. `--fix-safe` applies only `high` confidence edits that keep assurance (`same`).

The JSON's `skipped_rules` lists rules that need data cigen doesn't read yet (git or run history), and `unreadable`
lists workflow files it couldn't parse.

## The JSON report

```json
{
  "cigen": "0.3.0",
  "schema": 1,
  "providers": ["github"],
  "rules": [
    "checkout-depth",
    "job-timeout",
    "pin-actions",
    "pr-concurrency-cancel",
    "setup-cache"
  ],
  "skipped_rules": [],
  "unreadable": [],
  "findings": [
    {
      "id": "setup-cache:.github/workflows/ci.yml:test:1:actions/setup-node",
      "rule": "setup-cache",
      "version": 1,
      "title": "Cache dependencies in the setup action",
      "category": "cache",
      "cigen": "generates",
      "impact": "high",
      "detection": "static",
      "confidence": "high",
      "assurance": "same",
      "evidence": [
        {
          "file": ".github/workflows/ci.yml",
          "line": 9,
          "text": "actions/setup-node@v4 in job `test` ..."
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
      "prompt": "Add `cache:` to the `actions/setup-node@v4` step ...",
      "why": "...",
      "verify": [
        {
          "run": "cigen analyze --rule setup-cache --path .github/workflows/ci.yml",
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

- `id` is a fingerprint: the rule and where it fired (the file, then the job, then the step's index and action). It
  never contains a line number, so it survives unrelated edits, and the baseline names findings by it.
- `edits` are `set` (a key, adding it and any missing parent mappings), `remove` (a key whose value is a scalar) and
  `pin` (a `uses:` pinned to the commit its ref names now, resolved over the network by `--fix`). cigen edits whole
  lines and keeps comments. When it can't place an edit exactly (in a flow mapping like `with: { a: 1 }`, for
  example), the finding's `edits` is empty and its `prompt` says what to do.
- `diff` shows the edits cigen can apply without the network.
- `schema` changes whenever a field an agent reads changes.

## Fixing

`cigen analyze --fix <id>` applies one finding's edits (repeat `--fix` for more), and `--fix-safe` applies every new
finding whose rule is high confidence and keeps assurance. Each finding's `verify` commands then check the fix:
`cigen analyze --rule <rule> --path <file>` reports nothing once it's fixed.

A pin resolves the action's ref with the same requests `cigen hash` uses, and keeps the ref as a comment:

```yaml
# fragment
- uses: actions/checkout@0123456789abcdef0123456789abcdef01234567 # v4
```

## The baseline

A project can accept findings it doesn't want to fix: `cigen analyze --write-baseline` writes every current finding
to `.cigen/analyze-baseline.yml`, and later runs mark only the others as `new`. `--fail-on-new` exits 1 when there's
a new finding, for a CI job. `--write-baseline --prune` drops entries no finding matches any more. Each entry keeps
its rule's `version`, so a rule whose logic changes reports its findings as new once. Add a `reason:` to an entry to
say why it's accepted; rewriting the baseline keeps it.

## Limits

- Only GitHub Actions workflows are read. CircleCI comes later.
- Rules that need git history (job skipping, path filters) or run history (sharding, merge queues) aren't built yet.
- A few workflow layouts GitHub accepts are stricter for cigen's position parser (a flow sequence whose `]` sits at
  its key's indent). Rules still run on them, but their findings point at line 1 and carry no edits.
- `checkout-depth` reads the job's commands and actions, not the scripts they call, so it's low confidence.

## Contributing a rule

Rules are data, so most rules are a pull request with one YAML file and its fixtures. The format, the facts a rule can
read and the review checklist are in
[`analyze/CONTRIBUTING.md`](https://github.com/DocSpring/cigen/blob/main/analyze/CONTRIBUTING.md).
