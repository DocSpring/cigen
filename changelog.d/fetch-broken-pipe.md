### Skipping

- A blob fetch that git refused before reading the object IDs (it failed at once) is retried with
  `CIGEN_CHECKOUT_TOKEN`, like any other failed fetch: the closed pipe had ended the fetch without the token's try.
