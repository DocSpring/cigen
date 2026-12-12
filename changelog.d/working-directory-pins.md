### Skipping

- Toolchain pins (`mise.toml`, `.tool-versions`, `.nvmrc` and the rest) in a directory a step runs in, or between it
  and the root, are in the job's hash, as the root's are (#701). That covers a step's `working-directory`, an action's
  `working_directory` input, `defaults.run.working-directory` and each directory a script's `cd` reaches. Before, only the root's counted, so a job whose mise
  action ran in `mobile` skipped when `mobile/mise.toml` pinned a new version.
