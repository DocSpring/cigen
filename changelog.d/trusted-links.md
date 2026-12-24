### Skipping

- A step under `trust_inputs` that cigen can't read, and that runs `ln` or `cp -s`, makes a later write through the
  folder its link may be in always run the job: under the literal folder the link's name starts with, or anywhere
  when there's none. So does one that runs `cp`, `mv`, `rsync` or `ditto` while the checkout holds a link or the job
  made one. Before, a link such a step made or copied went unrecorded, and a write through it skipped (#999).
- `cp -s` makes a link as `ln -s` does, and a later read or write of a link the job made (`ln -s /etc/hosts h`, then
  `echo x > h`) makes the job always run. Before, both skipped (#999).
