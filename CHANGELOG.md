# Changelog

Each release's section is its GitHub release notes.

## 0.2.0

cigen was rebuilt from 0.1.0 as a CI compiler whose job is skipping work that already passed. The config format changed,
so a 0.1.0 config needs editing: `cigen validate` lists everything to change.
[STATUS.md](https://github.com/DocSpring/cigen/blob/main/internal_docs/STATUS.md) lists what works and what doesn't yet.

### Config

- One schema in two layouts. `cigen.yml` holds the whole config. `.cigen/` is the same document split into files:
  `config.yml`, `commands/<name>.yml`, `workflows/<name>.yml` and `workflows/<name>/jobs/<job>.yml`. Both load to the
  same config and hash the same. Having both layouts, or a key defined in two files, is an error.
- Strict keys: an unknown key is an error that names its file and key path and says what to write instead.
- Renamed: `requires` is now `needs`, `source_files` is now `inputs`, `source_file_groups` is now `input_groups`, and
  `provider: github-actions` is now `provider: github`. Input groups can include other groups (`@group`).
- Keys only one provider understands go in a `github:` or `circleci:` block, at the top level, in a workflow or in a
  job. cigen passes them through untouched. GitHub's `on:`, `permissions` and `concurrency` live in the workflow's
  `github:` block.
- Keys for features that were never built are now errors: `skip_if`, `trigger`, `runner`, `docker_build` and others.
- JSON schemas for editors in `schemas/v1/`, generated from the types the loader uses.
- Steps keep every key they're given (`name`, `if`, `id`, `shell` and the rest), and those keys are hashed. 0.1.0
  dropped the keys it didn't model.

### GitHub Actions

- A step that names a command is replaced by the command's steps, with `<< parameters.x >>` filled in. A missing or
  undeclared parameter is an error.
- A job's `services` become service containers, from the top-level `services` definitions.
- The top-level `github:` block is merged into every workflow, and a key the workflow's own `github:` block sets wins.
- A step the provider can't render is an error naming the job and step, where 0.1.0 silently dropped it.

### Skipping

- A job's hash covers more than its declared `inputs`: the commands it uses, the services it names, the top-level
  provider blocks, every project file its steps name (scripts, local actions), and the root toolchain pins, lockfiles
  and `package.json` `packageManager`.
- The GitHub Actions skip-cache key was a constant string, so a job could skip after its inputs changed. It's now the
  job's hash, and end-to-end tests run the generated workflows in a GitHub Actions simulator to check that changed
  inputs run and unchanged ones skip.
- Generated output is deterministic.

### Install

- Release archives for Linux (static musl builds, x86_64 and arm64) and macOS (x86_64 and arm64). Each holds `cigen`
  and its provider plugins, with a `.sha256` beside it.
- `install.sh` installs the latest release or a given version, after checking the archive's SHA-256.
- cigen finds its provider plugins in `CIGEN_PLUGIN_DIR` when that's set, otherwise beside its own executable. It no
  longer falls back to a path from the machine that compiled it.

## 0.1.0

The first release (September 2025).
