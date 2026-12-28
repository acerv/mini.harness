# Security

## Reporting a vulnerability

Write to Andrea Cervesato <andrea.cervesato@linux.dev>, not in a public
issue. Tell the version (`mh --version`), the kernel (`uname -r`), the
config without its keys, and how to reproduce it.

Fixes go in the latest version only.

## What counts

- With `--sandbox`, a tool that changes files out of the project, reads
  what was not granted, reaches the network, or writes `.git/hooks` or
  `.git/config`.
- A command of the model that gets the API keys from the environment or
  the memory of `mh`.
- `web_fetch` reaching a private address, or a host out of `web_hosts`.
- Keys or logins written where other users can read them.

## What does not

- Without the sandbox, the tools run as you: they can do what you can.
- `[permissions]` are a convenience, not a boundary.
- What the model leaves in the project runs as you once you build, test or
  commit out of the sandbox.
- The limits listed in [Sandbox](docs/configuration.md#sandbox).

See the [Security model](README.md#security-model) for the whole picture.
