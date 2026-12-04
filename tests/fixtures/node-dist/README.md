A stand-in for Node's release index (`https://nodejs.org/dist/index.json`), so tests never fetch from the network.
`tests/support::cigen()` and the module scenarios' simulated runner point `CIGEN_NODE_DIST_URL` here. It lists a few
real releases with only the fields cigen reads, and never changes, so a loose Node version (`22`, `lts/*`) resolves the
same way in every test run.
