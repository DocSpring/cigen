### Config

- The `python` module installs free-threaded builds (`3.14t`), PyPy (`pypy3.11`) and versions with only prereleases
  (`3.15`). Each floats on its own releases, PyPy's from PyPy's release list. A cigen `matrix:` job can give each
  instance its own Python with `version: '${{ matrix.python }}'` (#783).
