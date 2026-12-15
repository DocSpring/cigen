### Skipping

- The search for a file that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` follows fewer mere mentions. A file
  that a `package.json` names only as data (`sideEffects`, `files`, the dependency maps) is searched by its own text,
  and what it names isn't followed. The same goes for a Markdown file that a Python, Ruby or JavaScript file names in
  a docstring or a string, unless the file may run it. A step that runs `npm run build` is no longer refused for a
  writer that only a bundler hint leads to.
