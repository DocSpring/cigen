### Skipping

- The search for a file that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` reads only the `package.json` scripts
  a package-manager command runs. `pnpm exec eslint` runs none, and `pnpm run build` runs `build` and its hooks, so a
  writer that only another script leads to no longer refuses the step. The workspace's member packages and the
  managers' settings files (`.npmrc`, `.pnpmfile.cjs`, `.yarnrc.yml`) are searched now too.
