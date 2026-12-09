### Skipping

- Command inputs (#242): an `inputs` or `input_groups` entry `{ command: date -u +%F, name: TODAY, timeout: 10 }` puts
  the SHA-256 of what the command prints into the job's hash, so a value that moves without a commit (a date, another
  project's latest release) reruns the job. Under the planner the plan runs each command (per timeout) once and hands
  each job its output, and `name:` gives the job's steps the hashed value. A command that fails, prints nothing, times
  out or prints more than 1 MiB (64 KiB with `name:`, which travels through GitHub's job outputs) makes the job run.
  Refused: an empty command, `${{ … }}` or `<< … >>` in it, a timeout outside 1 to 60, a bad name, one starting
  `CIGEN_`, `GITHUB_` or `RUNNER_`, `NODE_OPTIONS` or `CI`, a name that changes which programs later steps run
  (`PATH`, `BASH_ENV`, `LD_PRELOAD`, `CC` and their kin), a name used twice or set by the job's `env:` or on a job
  that always runs, and a job on Windows.

### Commands

- `cigen hash --export-env github|bash` gives the job's steps its named command outputs through `$GITHUB_ENV` or
  `$BASH_ENV`, and `cigen replay --assume-fixed-commands` treats command outputs as never changing (by default a job
  with a command input runs on every replayed commit).
