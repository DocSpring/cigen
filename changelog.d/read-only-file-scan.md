### Skipping

- A step that only reads a project file (`cp .env.test .env.development`, `grep A .env.test`) no longer counts as
  running the scripts the file names, so a comment that names one writing `$BASH_ENV` doesn't refuse the steps after
  it. This applies to `cat`, `cp`, `grep`, `head`, `tail`, `wc`, `diff` and `cmp`, in a pipeline of those alone. A
  file sourced, run, piped into a shell or named anywhere else is still searched.
