### Upgrading

- Jobs that use an action from another repository by tag or branch (`uses: actions/setup-node@v4`, `@main`) get a new
  hash once on upgrading, since their hash now covers the commit the ref points to, and run once.

### Skipping

- An action from another repository named by a tag or branch is hashed by the commit the ref points to when the job
  is hashed, so moving the tag to new code reruns the job, and moving it back to code that passed skips again. That
  covers the job's steps, the steps of commands it uses, and the steps of local composite actions, however deep. An
  action pinned to a full commit SHA isn't looked up.
- Hash steps now make network requests: one git `ls-refs` request (not an API call) for each distinct `owner/repo@ref`,
  to the run's own server (`GITHUB_SERVER_URL`), 2 seconds each and 10 seconds of request time in all, with answers
  capped at 1 MB. Under the planner the plan resolves the refs and hands each job the commits it hashed
  (`CIGEN_ACTION_REFS`). The job's hash step checks them again, and a ref that moved since the plan, or can't be
  checked, makes the job run without recording a pass.
- `CIGEN_ACTIONS_TOKEN`, set in the workflow's `env:` from a secret, lets cigen read private and internal action
  repositories. It's sent to the run's own server only. `GITHUB_TOKEN` is never sent.
- A job runs every time, with a warning, when a ref can't be resolved:
  - no network;
  - a private action without `CIGEN_ACTIONS_TOKEN`;
  - a missing tag or branch;
  - a name that's both a tag and a branch;
  - a short SHA;
  - an action reached through GitHub Connect on GitHub Enterprise Server: pin those by commit SHA.
- A step's `uses: docker://image:tag` is hashed by the digest its tag points to, like a job's image.

### Commands

- `cigen replay` treats action refs like image tags. A job using an action by tag or branch counts as running on every
  commit, since no server keeps where a ref pointed in the past, unless `--assume-fixed-images` is given.
