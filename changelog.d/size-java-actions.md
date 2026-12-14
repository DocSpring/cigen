### GitHub Actions

- A job checks the files under `.github/cigen/` that it runs in one step, right after the checkout. The step lists
  each file's SHA-256 for `sha256sum -c` (or `shasum -a 256 -c`), which names a missing or hand-edited file and fails
  the job before any of the files runs. This replaces the check each step carried before its script. `skip-end` is
  left out, because `skip-start` compares both skip actions with the workflow's digest before `skip-end` runs.
- `skip-start` checks `.github/cigen/install.sh` before it runs it, so a hand-edited install script fails a job that
  would otherwise skip. A planned job that never looks up its own pass leaves `install.sh` to the plan job's check.
- The gate records no pass when `cigen_plan` failed. Every job ran in that run, so the cost is a rerun next time.
- On a GitHub runner, outside a container, the `java` module's steps run through two local actions that
  `cigen generate` writes, `.github/cigen/java-restore` and `.github/cigen/java-save`. A job carries one step for each
  rather than eight. The actions' digest is in each job's hash, so a cigen release that changes them reruns the jobs
  that use them. A container job carries the steps inline, as before.
