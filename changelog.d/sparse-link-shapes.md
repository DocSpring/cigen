### Skipping

- A sparse planner hashes a local action reached through a symbolic link to its folder (`uses: ./acts/check` with
  `acts` linking to `.github/actions`), and a step's script through a link to a submodule the checkout left out, as a
  full checkout does. Before, both made the job always run under a sparse planner. Jobs with a local action through a
  link hash differently once after upgrading.
