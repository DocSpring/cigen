### Commands

- `cigen replay` reads git's file list and submodule pins once per commit, not once per job: every instance of a
  matrix job, and each job's needs hashed again with it, listed every pattern over the same tree, so a large matrix ran
  `git ls-files` hundreds of times per commit (a 15-instance matrix over three commits: 7,157 git runs piping 3.7 GB,
  now 356 piping 14 MB). Each job's hash is unchanged.
- `cigen replay --format json` lists each commit's `hashes`: every run it hashed, with its hash at that commit. That's
  the hash `cigen hash` computes there unless the run has an image by tag (its own, a container's or a service's), an
  action by tag or branch, or a floating Rust channel or loose Node version: replay hashes those as it models them, not
  as a live `cigen hash` resolves them today.
