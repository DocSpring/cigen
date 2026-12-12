### Skipping

- A job that runs a package runner without an exact version now always runs. `pnpm dlx`, `yarn dlx`, `pnpx`, `uvx`,
  `uv tool run` and `pipx run` fetch the registry's current version, which no file the job hashes holds. `npx`,
  `npm exec` and `bunx` still read when a `package.json` where the step runs declares the package, since they run the
  copy the lockfile installs. Before, all of these were read, so a new release could leave the job skipping on an old
  pass (#715).
