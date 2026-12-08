### Commands

- `cigen generate --output` above the project must be the root of the repository it's in, where CI runs the
  generated steps: an output between the two (`--output packages` for `packages/x`), or above the repository, gave
  those steps a wrong `--base-dir` without a word. It's now refused (code `output_not_repository_root`), naming the
  root to use.
