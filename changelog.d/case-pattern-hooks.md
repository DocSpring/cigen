### Skipping

- A command substitution in a `case` pattern (`case x in $(sh "$S")) …`) is now read as the step's own command, as one
  in the `case` word already was: bash runs it to expand the pattern. Before, its commands went unread (#499).
- A redirection, `tee` or other write into `.git`, `.cargo`, `.bundle`, `.config` or `.husky`
  (`echo x > .git/hooks/pre-commit`) now makes the job always run, as a copy there already did: it changes what a
  later git or cargo command runs (#499).
