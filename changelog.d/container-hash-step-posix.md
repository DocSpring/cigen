### GitHub Actions

- A container job (a job with `image:`) no longer fails at its "Compute source hash" step with
  `set: Illegal option -o pipefail`. The step runs under the image's `sh` with no `shell:`, and 0.2.0 and 0.2.1 started
  it with `set -euo pipefail`, which a dash older than Debian's 0.5.12-7 refuses: images based on Debian bookworm or
  Ubuntu 22.04 or 24.04 (`node:20`, `ruby:3.3`, `ubuntu:24.04`), with or without `defaults.run.shell`. The step is POSIX
  `sh` now, as in 0.2.2. ([#345](https://github.com/DocSpring/cigen/issues/345))
