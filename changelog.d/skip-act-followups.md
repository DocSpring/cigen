### Skipping

- Under `act`, `cigen plan --github-decide` and `cigen record` read `ACT` without case, as the gate's
  `env.ACT != 'true'` does, and `cigen plan --github-decide` still refuses a malformed `--hash`.
