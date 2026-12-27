### Skipping

- The `node` module no longer makes every job in a pnpm workspace run every time when a package depends on another
  member's build output by path (`"@x/api": "../../packages/api/dist"`, a `link:` to a gitignored folder). It hashes
  every tracked file of the workspace member that holds the folder, so a change to that member's sources reruns the
  job. A folder in no listed member still runs every time (#1089).
