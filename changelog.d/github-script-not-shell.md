### Skipping

- `actions/github-script`'s `script` is read as JavaScript, not shell. An apostrophe in a comment or a string no
  longer makes the job run every time. A script that holds text that could reach a file or a module (`require`,
  `import`, `process`, `fs`, `exec`, `__` and others), a computed member access (`payload['head']`) or an expression
  outside a string literal is still refused.
