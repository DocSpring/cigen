### Skipping

- On CircleCI, a step that starts with `source $BASH_ENV` (or `. "$BASH_ENV"`) no longer makes the job always run or
  hash every file ([#918](https://github.com/DocSpring/cigen/issues/918)). Bash has read `$BASH_ENV` before the step's
  first command, so the line changes nothing there. It counts only as the step's first command, alone on its line, in
  a step that runs bash, and not after a trusted or non-strict step that writes to `$BASH_ENV`.
