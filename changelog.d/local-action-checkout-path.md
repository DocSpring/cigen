### Skipping

- A local action used through a checkout's subdirectory (`uses: ./src/.github/actions/up` under
  `checkout: { path: src }`) is read from the project's `.github/actions/up` (#693). Before, cigen looked for it at
  `src/.github/actions/up`, said it couldn't place it, and made the job unhashable.
