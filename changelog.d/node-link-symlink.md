### Skipping

- A `node` module job whose local package is reached through a symbolic link git tracks
  (`"@scope/api": "link:packages/client-ts"`, with `packages/client-ts` a link to `../../packages/client-ts`) can skip
  (#445). The package is read where the link leads, and the link itself is an input, so changing the package or
  pointing the link elsewhere reruns the job.
