### Skipping

- Under `act`, a GitHub workflow with a pass store no longer reads or records passes in it: `cigen plan --github-decide`
  reads none (every job runs), `cigen record` records nothing, and the gate's record step has `env.ACT != 'true'`. A
  pass from a local run could have skipped the job in CI.
