### Skipping

- A step that runs `pre-commit`, `prek` or `lefthook` now counts the runner's config (`.pre-commit-config.yaml`,
  `prek.toml`, `lefthook.yml` and every other name the runners' docs give), the project files the config names (a local
  hook's `entry: tools/lint.sh`) and lefthook's `.lefthook/` scripts as inputs (#544). Before,
  `pre-commit run --all-files` skipped after an edit to the config or a local hook's script.
- The commands a hook runner's config runs (lefthook's `run:`, `files:`, `runner:` and `templates:`, a local hook's
  `entry` and `args`, with YAML merge keys applied) are read as a step's are, and a runner a matrix value or a command
  parameter names is read with each value (#544). - Where a hook runner may read what cigen doesn't model, the job
  always runs: a config chosen by `-c`, `--config` (or a prefix such as `--conf`) or `LEFTHOOK_CONFIG`, a config an
  earlier step writes, a run from another folder (`working-directory`, `cd`, `--chdir`, prek's `--cd`), prek's workspace
  mode (prek settings in any `pyproject.toml` or `Cargo.toml` included), lefthook's `extends`, `remotes`, `source_dir`
  and `root` in any layout, a config cigen can't parse, `pre-commit/action`, `j178/prek-action` and
  `cloudposse/github-action-pre-commit` (in a local action too, however deeply nested), a local action that runs a
  runner at any depth, and a runner a config's command runs (#544).
- A local composite action's `run:` steps are read as the job's own are: what they name is hashed, and what cigen
  can't read in them (a program named by an expression or a variable, such as `${{ inputs.tool }} run`) makes the job
  always run, with a warning that names the action. A step's `working-directory:` applies to what its `run:` names
  (#654).
