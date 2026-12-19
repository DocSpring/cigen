### Skipping

- A step that runs `pre-commit run` or `lefthook run` now hashes the runner's config and the project scripts its hooks
  run ([#544](https://github.com/DocSpring/cigen/issues/544)). Before, editing `.pre-commit-config.yaml`,
  `lefthook.yml` or a local hook's script left the job skipping.
