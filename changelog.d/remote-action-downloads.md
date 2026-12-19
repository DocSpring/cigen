### Skipping

- A composite action from another repository whose `run:` steps download what they run makes the job run every time:
  a download piped into a shell (`curl … | sh`), a download by a program cigen doesn't model, or a package runner at
  the registry's current version (`pnpm dlx`, `uvx`). `cigen explain` names the action and the step. A job's own
  `curl … | sh` is now refused as "a download piped into a command that may run it".
