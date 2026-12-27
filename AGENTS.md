# Rules

- make sure that code is formatted
- clippy must show no errors
- tools description must be simple
- we support Linux only
- add only tests which are testing our code base, not crates
- tests must stay in a separate folder
- make sure we don't leak any memory
- don't duplicate code
- after an implementation, make sure it's elegant and well written
- write native Rust tests, no python in there

# Project

- mini.harness restarts `~/Projects/harness` without the sandbox; the
  binary is `mh` and its files live in `~/.mh`
- port code from harness instead of rewriting it, dropping the sandbox:
  ours is `mh-sandbox`, a library that depends on no other crate of the
  workspace
- keep `README.md` and `docs/` in step with the code: options, config
  keys and behavior
- commit with a Signed-off-by (`git commit -s`)
- check with `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets` and `cargo test --workspace`
