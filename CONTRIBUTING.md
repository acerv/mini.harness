# Contributing

Bug reports and patches are welcome, as
[issues](https://github.com/acerv/mini.harness/issues) and pull requests.
Open an issue before a large change: a feature has to be worth the code it
takes, see [Design choices](docs/architecture.md#design-choices).

In a bug report, tell the version (`mh --version`), the distribution, the
kernel (`uname -r`), the terminal, and whether the sandbox was on. Remove
the keys and private code from what you paste.

## Patches

These must pass, as in the CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

The tests of the sandbox need Linux 6.12 and a system that lets users
create namespaces, see [Ubuntu](docs/configuration.md#ubuntu). They cannot
run inside `mh --sandbox`.

- Keep one change per commit, and sign it off with `git commit -s`: this
  certifies the [Developer Certificate of Origin](https://developercertificate.org).
- Write tests in the `tests/` folder of the crate, for our code and not
  for its dependencies.
- Keep `README.md` and `docs/` in step with the code.
- Do not duplicate code, nor add a crate for what a few lines do.

[Architecture](docs/architecture.md) tells what each crate does. The
project is under GPL-3.0-or-later, and so are the contributions.
