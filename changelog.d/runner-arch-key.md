### Upgrading

- On GitHub, the in-job skip key now names the runner's architecture (`job-skip-<os>-<arch>-<job>-<hash>`), so each job
  that checks its own pass in the job runs once after upgrading, without a pass under the new key.

### Skipping

- A job whose runner cigen hashes as unresolved (an expression with no `runner_platform`, or a stated one reading
  `matrix`, `needs` or `env`) no longer skips on another architecture's pass: when its runner moves from x64 to arm64
  on the same OS (a repository variable changed from `ubuntu-24.04` to `ubuntu-24.04-arm`), it runs (#258). A planned
  job is hashed by the label its runner resolved to, so a move to another label already ran it. A label that both
  architectures serve (a self-hosted pool, `runner_platform: linux`) still shares one pass between them under the
  planner: name the architecture.
