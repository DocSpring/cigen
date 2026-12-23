### Skipping

- After a step that may install git hooks, `npm run verify`, `yarn verify` and `npm view react version` no longer
  make the job always run (#574). Any npm word starting `vers` or `veri` counted as `npm version`, which commits and
  runs the hooks. That word now counts only where it could be npm's command, so a script name after `run`, or the
  words after `view`, don't. With yarn only `version` itself counts. `npm version patch`, `npm --prefix . version`
  and `corepack yarn version` still count, and so does any command where cigen can't tell which word is npm's
  command.
