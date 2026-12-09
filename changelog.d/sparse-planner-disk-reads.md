### Skipping

- A sparse planner (`planner: { checkout: sparse }`) hashes a local action whose steps use `$GITHUB_ACTION_PATH`, and a
  step's script reached through a link to a folder it left out (`bin -> scripts`, `run: sh bin/run.sh`), from git as
  a full checkout does, so those jobs can skip there. A script named through a link inside the project counts as the
  file it leads to (`scripts/run.sh`), in a full checkout too: such jobs hash differently once after upgrading.
