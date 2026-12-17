### Skipping

- A trusted step's comments no longer name directories. A comment such as `# first line (only).` split to `.`, so a
  trusted step at the project's root hashed every tracked file, and its job reran on any commit. A `#` counts as a
  comment only where bash starts one; text cigen isn't sure of is read whole, as before.
