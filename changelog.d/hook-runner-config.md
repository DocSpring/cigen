### Skipping

- A step that runs `pre-commit`, `prek` or `lefthook` now counts the runner's config (`.pre-commit-config.yaml`,
  `prek.toml`, `lefthook.yml` and every other name the runners' docs give), the project files the config names (a local
  hook's `entry: tools/lint.sh`) and lefthook's `.lefthook/` scripts as inputs (#544). Before,
  `pre-commit run --all-files` skipped after an edit to the config or a local hook's script.
- Where a hook runner may read what cigen doesn't model, the job always runs: a config chosen by `-c`, `--config` or
  `LEFTHOOK_CONFIG`, a run from another folder (`working-directory`, `cd`, prek's `--cd`), prek's workspace mode,
  lefthook's `extends`, `remotes`, `source_dir` and `root`, `pre-commit/action`, and a local action or command parameter
  that runs a runner (#544).
