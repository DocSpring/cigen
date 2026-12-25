### Skipping

- An archive extracted by `cpio -i`, `jar x`, `python3 -m tarfile -e`, `pax -r`, `dpkg -x` or `dpkg-deb -x`, `ar xP`,
  `unrar x`, `unar`, `ditto -x`, `unsquashfs`, `cabextract`, `bsdunzip`, `lha x` or `arj x` now makes the job always run, as `tar -P` does: each may
  write a member's absolute or `..` path wherever the archive says, and none of their manuals says it strips both.
