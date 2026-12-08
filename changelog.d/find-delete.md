### Skipping

- A step that deletes what `find` finds no longer costs the job its skips (#434):
  `find … -exec rm -rf -- {} +` (or `-execdir`, `'{}'`, `';'`, `\;`), `find … -delete` and
  `find … -print0 | xargs -0 rm -rf --` are read, since neither `find` nor `rm` runs anything it's given. Only a shape
  whose targets stay inside where `find` starts is read: relative paths without `..`, nothing followed through a
  symlink, tests by name, path, type or depth (a quoted glob such as `-name '*.pyc'` included), `rm` with only its
  delete options, and `xargs -0` straight after one plain `find … -print0`. A lone `{}` is a plain word, as bash reads
  it, rather than a brace expansion. A delete can widen what a later tool reads (an `.eslintignore` removed): list
  what it then reads in `inputs`.
