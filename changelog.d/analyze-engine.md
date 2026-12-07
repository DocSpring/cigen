### Commands

- `cigen analyze` reports the CI best practices a repository's GitHub workflows miss, cigen or not: cancelling
  superseded pull request runs, setup-action caching, pinned actions, job timeouts and shallow checkouts. Each finding
  has a stable id, its evidence, the edits that fix it (with a diff), a prompt for an agent and commands to check the
  fix. `--format json` is for agents, `--fix <id>` and `--fix-safe` apply edits, and `.cigen/analyze-baseline.yml`
  with `--fail-on-new` reports only new findings.
