### Skipping

- Fixes a false skip: a copy, move or extraction into the project by the workspace's own path
  (`cp -a tools/sub ~/project/x` on CircleCI, `"$GITHUB_WORKSPACE/x"`) didn't record the links it may have put there. A
  later path through one (`x/up/q.log`, where `tools/sub/up` is a link) wasn't refused. The same copy written relative
  to the project was.
- Fixes a false skip: a trusted step cigen can't read whose destination is under another user's home
  (`~circleci/project/x`) or `~+` counted as writing outside the project. It now counts as a write that may land anywhere.
