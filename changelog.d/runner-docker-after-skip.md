### GitHub Actions

- `runner_speedups:` restarts Docker after a job's skip check, in a step of its own ("Speed up Docker"), so a job that
  skips no longer pays for the restart (0.5 s on x64, 2.5 to 3 s on arm64).
