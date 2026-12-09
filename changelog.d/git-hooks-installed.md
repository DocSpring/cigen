### Skipping

- A git command that runs hooks (`git commit`, `push`, `merge`, `checkout` and the rest) after a command that may
  install them now makes the job always run, in the same step or a later one (#533). Before, `pre-commit install`,
  `npx husky` or an `npm ci` whose `prepare` script runs husky, then `git commit`, skipped though the hook script
  wasn't an input. An install with `--ignore-scripts` installs none.
