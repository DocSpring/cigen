### Skipping

- `actions/github-script`'s `script` is read as JavaScript, not shell. An apostrophe in a comment or a string no
  longer makes the job run every time. Only a script whose names are all keywords, its own declarations or a
  short list of safe globals (`github`, `context`, `core`, `JSON` and the like) is read. A computed member other than a
  digit, text such as `require` or `process` anywhere in it, or an expression outside a string literal still refuses
  the step.
