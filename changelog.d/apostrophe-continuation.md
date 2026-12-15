### Skipping

- An apostrophe in a `#` comment or inside double quotes no longer stops cigen joining the continued lines after it.
  Before, a step such as `# the engine's features` followed by `cargo build \` and a continued line was refused.
- A line continuation inside single quotes after a double-quoted apostrophe (`echo "it's" 'a \` and a next line) is no
  longer joined: the shell reads the backslash as it is, and cigen now does too.
- After an ANSI-C quote (`$'…'`), a `${…}` with a quote or escape inside, or a here-doc, cigen joins no more continued
  lines in the step, so a continuation after one is refused.
