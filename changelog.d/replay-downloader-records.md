### Commands

- `cigen replay` records a downloader's pass as the generated GitHub workflow does (#285): one whose download may pass
  on nothing records only when the jobs it downloads from ran their steps, and never behind one it can't read (a
  GitHub matrix). Before, replay took every run as recording, and counted skips CI never makes.
