### Config

- The `deno` module installs Deno at the version the project pins in `.dvmrc` or `.tool-versions`, or in `version:`,
  and caches `DENO_DIR`: `modules: [deno]`. A line such as `2.x` resolves to the newest stable Deno release when the
  job is hashed, so a new release reruns the job, and the job installs the release its hash names. A channel such as
  `canary` or `lts` is refused. GitHub Actions only (#1086).
