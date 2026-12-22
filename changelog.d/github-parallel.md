### Commands

- `cigen replay` on a GitHub config hashes commits in parallel, one worktree per core, and then decides them in commit
  order, as the CircleCI replay does (#885). Its report is unchanged. On 16 cores, replaying cigen's own last 40
  commits takes 12 s, where one core takes about 60 s.
