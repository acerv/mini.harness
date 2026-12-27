# mini.harness plan

mini.harness (`mh`) restarts harness (`kl`, `~/Projects/harness`) without
the sandbox. The port is done; this page keeps its goals, what it dropped
and what is left.

## Goals

- Simplicity and speed above all: little code, few dependencies, one
  process, a UI that keeps up with the agent.
- One way to run tools, so no executor, worker or protocol.
- Each crate of harness has to earn its place again.

## What went

- `harness-sandbox`, all of it, and what served it in `harness-exec`: the
  executor, the worker, its protocol and the proxy.
- The options and the config section of the sandbox.
- Options that repeat a config key, but `--model` and `--thinking`: they
  rarely change from one run to the next, and `--config` picks another
  file when they do.
- Refusing to run as root, and gating the web tools behind `--network`.
- The symlink check on `AGENTS.md`. Skills, commands and private files
  keep theirs.
- The OAuth flows no provider uses: the localhost callback and the device
  code. A provider that needs one brings it back.
- Dependencies: `hakoniwa`, `seccompiler`, `caps`, `indexmap`,
  `openssl-probe` and `libc`; `nix`, now `rustix`; `scopeguard`,
  `thiserror`, `fnv`, `url`, `chrono` and `oauth2`, now small code of our
  own. Some still come in through other crates, as `fnv` through `h2`.

## What is left

- `--output-format json` and `stream`: one prompt prints text only.
