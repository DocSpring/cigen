### Skipping

- Any git command (or `hub`, or `gh pr checkout`) after a command that may install git hooks now makes the job always
  run, in the same step or a later one (#533). Before, `pre-commit install`, `npx husky` or an `npm ci` whose `prepare`
  script runs husky, then `git commit`, skipped though the hook script wasn't an input. Both are read through wrappers
  (`env`, `sudo`, `timeout`, and any program that may run the ones after it, like `flock`) and launchers (`npx`, `uvx`,
  `poetry run`, `corepack`); any `npm`, `pnpm`, `yarn` or `bun` command counts, since a script it runs may run husky,
  except an install with `--ignore-scripts`. The node module's install, a local action that installs and
  `pnpm/action-setup` with `run_install` count too. `npm version` and `yarn version`, which commit with hooks, count as
  git commands.
