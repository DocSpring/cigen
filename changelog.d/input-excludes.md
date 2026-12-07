### Config

- A job's `inputs` and an input group can be `{ include: [...], exclude: [...] }`: everything the includes match except
  what the excludes match, so `{ include: ['**'], exclude: ['plugins/**'] }` is the repository without its plugins, and
  a new directory is an input as soon as it exists. An exclude never removes a file a step names or a module adds, and a
  group's exclude applies only to that group. `cigen explain` shows what each exclude removed, and `cigen validate`
  warns about an exclude that removes nothing or covers a file the job derives. `inputs: [a]` and
  `inputs: { include: [a] }` hash alike. (#346)
