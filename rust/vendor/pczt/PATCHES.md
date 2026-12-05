# PCZT source

This directory vendors `pczt 0.10.0-keystone.0` from
https://crates.io/api/v1/crates/pczt/0.10.0-keystone.0/download.
The archive SHA-256 is
`2ddcc0b4cb11acd99a3b3d3c323652f0e2da10dcb4a8465227d79c9d93d8c75c`.
The published VCS revision is `82a2f89f334029822e35626da63d7d6ca7ef9ead`,
with `pczt` as its source directory.

`Cargo.toml` is the published, normalized manifest. `src`, `tests`, `README.md`,
and the released changelog originate in that archive. The MIT and Apache-2.0
license texts originate in https://github.com/zcash/librustzcash.

Local changes add explicit Orchard bundle-version entry points to the Verifier
and low-level Signer. The consensus-aware defaults and transaction construction
and extraction APIs retain their branch-ID validation. See the unreleased
changelog and the API rustdoc for their contracts.

Only `src/roles/verifier/orchard.rs` and
`src/roles/low_level_signer/mod.rs` differ from the published source. The
normalized manifest and all transitive dependency requirements are unchanged.
Trailing whitespace is normalized in the vendored documentation and license text.
