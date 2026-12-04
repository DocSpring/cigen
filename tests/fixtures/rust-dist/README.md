A stand-in for the Rust dist server (`static.rust-lang.org`), so tests never fetch from the
network. `tests/support::cigen()` and the module scenarios' simulated runner point
`CIGEN_RUST_DIST_URL` here. The checksums are made up: each is fixed, so a floating channel
(`stable`, `beta`, `nightly`) resolves the same way in every test run.
