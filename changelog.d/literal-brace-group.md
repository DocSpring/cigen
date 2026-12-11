### Skipping

- A brace group bash leaves as written, with no comma or `..` (`xargs -I{}`, `a{}b`, `{name}`), is read as text. Before,
  it made the job always run as "a brace expansion other than literal alternatives".
