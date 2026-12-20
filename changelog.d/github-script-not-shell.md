### Skipping

- `actions/github-script`'s `script` is read as JavaScript, not shell. An apostrophe in a comment or a string no
  longer makes the job run every time. A script that may read or run a project file (`require`, `import`, `fs`,
  `exec`, `glob`) is still refused, and so is an expression outside a string literal.
