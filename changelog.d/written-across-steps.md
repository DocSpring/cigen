### Skipping

- A file one step writes in the project and a later step of the same job runs (`curl … > out.sh`, then `sh out.sh` in
  the next step; `curl -o gen.sh`, or a copy to a named file) now makes the job always run (#500). Before, only writes
  outside the project were carried to later steps. After a step that writes files cigen can't list from its words, any
  later command that may run something makes the job always run too: a download named by its URL (`wget URL`,
  `curl -O`), `git clone`, `checkout` or `pull`, an extraction, a directory copy (`cp -r`, `rsync -a`), a write into
  a name cigen can't see (`curl -o "$OUT"`, `> out-${{ github.job }}.sh`), and a copy found inside another command
  (`aws s3 cp`). A local composite action whose steps name a file an earlier step wrote does as well. A package tool's
  `install` (`npx playwright install chromium`) writes nothing cigen counts.
