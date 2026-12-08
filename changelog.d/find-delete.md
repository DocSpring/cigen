### Skipping

- A step that deletes what `find` finds no longer costs the job its skips (#434):
  `find … -exec rm -rf -- {} +` (or `-execdir`, `'{}'`, `';'`) and `find … -print0 | xargs -0 rm -rf --` are read,
  since `rm` runs nothing it's given and deleting can't add a read. Only a shape whose targets stay inside where `find`
  starts is read: relative paths without `..`, nothing followed through a symlink, tests by name, path, type or depth,
  and `rm` with only its delete options. A lone `{}` is a plain word, as bash reads it, rather than a brace expansion.
