### Skipping

- An action's owner and repository, and its `with:` input names, are now read in any case, as GitHub reads them
  (#668). `Build-Contexts:` on `Docker/Build-Push-Action` used to be missed, so the job hashed without the extra
  context and skipped after an edit there. The same holds for `pnpm/action-setup`'s `run_install`,
  `download-artifact`'s and `upload-artifact`'s inputs, cache paths, a checkout's `ref` and the setup actions that
  decide which toolchains a job hashes. One input set twice in two cases makes the job always run.
