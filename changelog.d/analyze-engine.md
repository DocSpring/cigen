### Commands

- `cigen analyze` reports the CI best practices a repository's GitHub workflows miss, cigen or not: cancelling
  superseded pull request runs, setup-action caching, pinned actions, job timeouts and service
  containers whose health check runs more than once a second for the whole job. Each finding
  has an id that survives moved lines and inserted steps, its evidence, the edits that fix it (with a diff), a prompt
  for an agent and a command to check the fix (`cigen analyze --finding <id>`). Every edit is checked before it's
  offered: the edited file must parse to the original with exactly that change, or the finding has only its prompt.
  `--format json` is for agents, `--fix <id>` and `--fix-safe` apply edits, and `.cigen/analyze-baseline.yml` with
  `--fail-on-new` reports only new findings.
