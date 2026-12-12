### Skipping

- On GitHub, a job that checks its own pass runs its skip steps through two local composite actions that
  `cigen generate` writes beside the workflows, `.github/cigen/skip-start` and `.github/cigen/skip-end` (#628). The job
  carries one `uses:` step for each, in place of six steps, and its own steps a shorter condition. A skippable job takes
  about 1,600 to 2,300 fewer bytes of the workflow, so a large project stays under GitHub's 512,000-byte limit. The skip
  decision is unchanged: only an exact hit skips, a scheduled run never does, and only a passing run under a recording
  trigger records. The workflow passes `skip-start` a digest of both files, and a missing or edited action fails the job
  rather than skip it; the digest goes into the job's hash, so every such job runs once after upgrading. Commit
  `.github/cigen/` with the workflows, and leave it out of formatters (add it to `.prettierignore`); generate every
  config in a repository with the same release, since they share the actions. A job on Windows, one whose `checkout:`
  sets `ref`, `repository`, `path`, `sparse-checkout` or `filter`, and the entries of a planned GitHub matrix still
  carry the steps inline.

- In a job that uses the skip actions, the skip steps' outputs are `skip-start`'s, under the step id `cigen`: `run`,
  `job_hash` and `hit`. A step of yours that read `steps.job_skip_cache.outputs.cache-hit` gets an empty value there;
  read `steps.cigen.outputs.hit`. A read of `steps.compute_hash.outputs.<name>` is rewritten for you.

### Commands

- `cigen hash --skip-actions <digest>` checks cigen's skip actions against the digest the workflow was generated with
  and adds it to the hash. `cigen plan` shows the hash such a job computes in CI, and `cigen explain` says the digest is
  added there.
- `workflow_too_large` and the `workflow_size` warning say how many bytes the skip machinery takes in the workflow, and
  what to do: split its jobs by groups that don't need each other, shrink a matrix, or set `always_run: true` on jobs
  not worth skipping.
