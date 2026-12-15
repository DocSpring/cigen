### CircleCI

- A job's `checkout: { fetch-depth }` sets that job's checkout, as on GitHub. `fetch-depth: 0` is CircleCI's full
  `checkout` under a shallow project checkout, and a number above 0 fetches that many commits. Before, CircleCI jobs
  ignored the setting (#790).
