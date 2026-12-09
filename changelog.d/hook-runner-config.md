### Skipping

- A step that runs `pre-commit`, `prek` or `lefthook` now counts the runner's config (`.pre-commit-config.yaml`,
  `lefthook.yml` and their other names), the project files the config names (a local hook's `entry: tools/lint.sh`) and
  lefthook's `.lefthook/` scripts as inputs (#544). Before, `pre-commit run --all-files` skipped after an edit to the
  config or a local hook's script.
