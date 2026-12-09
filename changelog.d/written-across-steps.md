### Skipping

- A file one step writes in the project and a later step of the same job runs (`curl … > out.sh`, then `sh out.sh` in
  the next step; or `curl -o gen.sh`, a copy or an extraction) now makes the job always run, as it already did within
  one step. Before, the job could skip though what the later step ran had changed (#500). After a step that downloads,
  copies or extracts to a file cigen can't name (`curl -o "$OUT"`), any later command that may run something does
  too.
