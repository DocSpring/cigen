### Skipping

- A run in every workspace member now reads only the script it runs (#570). Before, every script in every member's
  `package.json` was read. This covers `pnpm -r run setup`, `npm run setup --workspaces` and
  `yarn workspaces foreach -A run setup`. A write in a member's other scripts no longer makes the job always run.
