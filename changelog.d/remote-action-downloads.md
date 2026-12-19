### Skipping

- A composite action from another repository whose `run:` steps download what they run makes the job run every time:
  a download piped into a shell (`curl … | sh`) or run from the file it was written to, a download by a program cigen
  doesn't model, or a package runner at the registry's current version (`pnpm dlx`, `uvx`). An action's version input
  counts as pinned only when the caller's `with:` or the input's default gives a version other than `latest`. `cigen explain` names the action and the step. A job's own
  `curl … | sh` is now refused as "a download piped into a command that may run it".
