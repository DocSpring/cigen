### Commands

- `cigen replay` reads git's file list and submodule pins once per commit, not once per job: every instance of a
  matrix job, and each job's needs hashed again with it, listed every pattern over the same tree, so a large matrix ran
  `git ls-files` hundreds of times per commit (a 15-instance matrix over three commits: 7,157 git runs piping 3.7 GB,
  now 356 piping 14 MB). Each job's hash is unchanged, the one `cigen hash` computes for it.
- `cigen replay --format json` lists each commit's `hashes`: every run it hashed, with the hash `cigen hash` computes for
  it at that commit.
