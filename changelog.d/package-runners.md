### Skipping

- A job that runs a package runner without an exact version now always runs. `pnpm dlx`, `yarn dlx`, `pnpx`, `uvx`,
  `uv tool run`, `pipx run` and `uv run --with` fetch the registry's current version, which no file the job hashes
  holds. Before, all of these were read, so a new release could leave the job skipping on an old pass (#715).
- `npx`, `npm exec` and `bunx` of a package without an exact version read only when a `package.json` where the step
  runs declares it and the job installed it earlier, in that directory or at a workspace root above it. npm runs the
  copy in `node_modules`, and fetches the newest release when there isn't one. The job then hashes the lockfiles of
  that directory and the ones above it, so a subdirectory's lockfile counts too. A range or a tag (`npx eslint@^9`)
  makes the job always run.

### Known limits

- An exact version's own dependencies resolve when the runner fetches it, so a new release of one can change what the
  job runs at the same hash.
