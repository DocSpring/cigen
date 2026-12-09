### Skipping

- A file one step writes in the project and a later step of the same job runs (`curl … > out.sh`, then `sh out.sh` in
  the next step; or `curl -o gen.sh`, a copy or an extraction) now makes the job always run, as it already did within
  one step. Before, the job could skip though what the later step ran had changed (#500).
