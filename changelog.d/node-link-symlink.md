### Skipping

- A `node` module job whose local package is reached through a symbolic link git tracks
  (`"@scope/api": "link:packages/client-ts"`, with `packages/client-ts` a link to `../../packages/client-ts`) can skip
  (#445). The package is read where the link leads, and the link itself is an input, so changing the package or
  pointing the link elsewhere reruns the job. A local package reached through a link that leaves the project, is
  absolute or dangles makes the job run every time, where before a `file:` path through one could skip while the
  files outside changed.
