### Skipping

- Under `skip: planner`, a job whose runner doesn't fix an architecture is left out of the plan and checks its own
  pass, whose key names the architecture (#1013). A planned pass names none, so a self-hosted pool such as
  `[self-hosted, linux]`, `runner_platform: linux` or `macos-latest` could skip an Arm run on an x64 run's pass.
  Add `X64` or `ARM64` to the labels, the architecture to `runner_platform` (`linux-x64`), or pin the macOS version
  to plan such a job again. `ubuntu-*` and `windows-*` labels count as x64 unless they end in `-arm`.
