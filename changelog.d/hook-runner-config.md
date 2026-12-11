### Skipping

- A step that runs `pre-commit`, `prek` or `lefthook` now counts the runner's config (`.pre-commit-config.yaml`,
  `prek.toml`, `lefthook.yml` and every other name the runners' docs give), the project files the config names (a local
  hook's `entry: tools/lint.sh`) and lefthook's `.lefthook/` scripts as inputs (#544). Before,
  `pre-commit run --all-files` skipped after an edit to the config or a local hook's script.
- The commands a hook runner's config runs (lefthook's `run:`, `files:`, `runner:` and `templates:`, a local hook's
  `entry` and `args`, with YAML merge keys applied) are read as a step's are, and a runner a matrix value or a command
  parameter names is read with each value (#544).
- Where a hook runner may read what cigen doesn't model, the job
  always runs: a config chosen by `-c`, `--config` (or a prefix such as `--conf`) or `LEFTHOOK_CONFIG`, a config an
  earlier step writes, a run from another folder (`working-directory`, `cd`, `--chdir`, prek's `--cd`), prek's workspace
  mode (prek settings in any `pyproject.toml` or `Cargo.toml` included), lefthook's `extends`, `remotes`, `source_dir`
  and `root` in any layout, a config cigen can't parse, `cloudposse/github-action-pre-commit`, and
  `pre-commit/action` or `j178/prek-action` at another version or with an input set by an expression (in a local action
  too, however deeply nested), a local action that runs a
  runner at any depth, and a runner a config's command runs (#544).
- A local composite action's `run:` steps are read as the job's own are: what they name is hashed, and what cigen
  can't read in them (a program named by an expression or a variable, such as `${{ inputs.tool }} run`) makes the job
  always run, with a warning that names the action. A step's `working-directory:` applies to what its `run:` names
  (#654), a nested local action's steps are read too (#647), and an action that calls itself with other inputs is read
  again, up to 16 deep.
- `pre-commit/action` v3.0.0 and v3.0.1 and `j178/prek-action` v3.1.0 and v3.1.1, with literal inputs, count as the
  `pre-commit run` or `prek run` they run, so a job that uses one can skip and hashes the runner's config. Before, it
  always ran.
