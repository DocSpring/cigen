### Skipping

- In a sparse, blobless checkout, hashing fetches the symbolic links a sparse checkout left out together, a fetch per
  round of directory links, rather than one fetch per link: Vite's lint job hashes with 2 fetches rather than 7, in
  1.3 s rather than 2.8 s.
