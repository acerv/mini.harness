# mini.harness plan

mini.harness (`mh`) restarts harness (`kl`, `~/Projects/harness`) without the
sandbox. Tools run in the `mh` process, as the user. The terminal UI comes
later, as `mh-tui`. Until then `mh` runs one prompt and exits.

## Goals

- Everything harness has, except the sandbox and the TUI.
- Less code: one way to run tools, so no executor, worker or protocol.
- The tools as they are in harness, one to one, with the features `mh`
  does not use yet.
- Fewer dependencies: each crate of harness has to earn its place again.
- Rust 2024.
- The rules in `AGENTS.md`: formatted, clippy clean, Linux only, tests in
  `tests/`, no leaks, no duplicated code.

## Layout

| Crate      | From harness                    | Holds                                                                                     |
| ---------- | ------------------------------- | ----------------------------------------------------------------------------------------- |
| `mh-tools` | `harness-exec`, without sandbox | `read`, `write`, `edit`, `ls`, `find`, `grep`, `bash`, `todo`, diff, seen files, dispatch |
| `mh-core`  | `harness-core`                  | Agent loop, retry, auth, OAuth, models, prompt, sessions, skills, commands, host tools    |
| `mh-cli`   | the print mode of `harness-tui` | A library and the `mh` binary: options, config, one prompt                                |

`mh-tui` will depend on `mh-core` and add the UI, the interactive chat,
`/undo`, `/diff` and the session picker. `mh-cli` is a library too, so
that `mh-tui` can reuse its session saving, statistics, signal handling
and the protection of the API keys.

Files live in `~/.mh`: `config.toml`, `auth.toml`, `oauth.toml`,
`AGENTS.md`, `skills/`, `commands/`, `sessions/`. `MH_*` environment
variables replace `HARNESS_*`.

## What goes

- `harness-sandbox`, all of it: hakoniwa, seccomp, landlock, AppArmor,
  mounts, netns, git guard, `--sandbox-info`, `--apparmor-profile`.
- From `harness-exec`: `sandbox.rs`, `worker.rs`, `protocol.rs`,
  `proxy.rs`, `Executor` and `--tool-executor`. `hosts.rs` moves to
  `mh-core`. The tools stay whole, `BashContext` included.
- Options: `--no-sandbox`, `--strict`, `--allow-read`, `--allow-write`,
  `--deny-read`, `--allow-connect`, `--network`, `--allow-host`,
  `--max-processes`, `--tmp-size`, `--max-memory`, and the `[sandbox]`
  section.
- Options that repeat a config key, but `--model` and `--thinking`:
  `--auto-compact-tokens`, `--web-host`, `--searxng-url`, `--pass-env`,
  `--allow-tool`, `--ask-tool`, `--deny-tool`, and the variables
  `MH_THINKING` and `MH_AUTO_COMPACT_TOKENS`. They rarely change from one
  run to the next, and `--config` picks another file when they do.
- Refusing to run as root, and gating the web tools behind `--network`:
  the web tools are always offered.
- The symlink check on `AGENTS.md`: a symlinked `AGENTS.md` is followed.
- Dependencies: `hakoniwa`, `seccompiler`, `caps`, `indexmap`,
  `openssl-probe`; `nix` (now `rustix`), `scopeguard`, `thiserror`, `fnv`
  and `chrono` (replaced by small code of our own). `chrono` is still in
  the tree through `oauth2`.

## What waits for the TUI

- Interactive chat, line mode, slash commands, `/undo`, `/diff`, themes,
  Markdown, `--notify`, the session picker (`--resume` without an ID).
- `ask_user` and `ask` permissions: `mh-core` keeps them, but with `-p`
  there is nobody to ask, so these tools are not offered.
- Background `bash` commands: `mh-tools` has them, but `mh` exits after
  one prompt, which stops them, so it does not offer them.
- Plan mode: `mh-core` has it, the TUI turns it on.
- `--output-format json` and `stream`: the first version prints text.

## What stays

- Agent: streaming, thinking levels, retry with backoff and `Retry-After`,
  parallel read-only tools, plan mode and steering kept in the API.
- Compaction: automatic at `auto_compact_tokens`, pruning of old tool
  outputs when the context is too large.
- Tools: `read` (with images), `write`, `edit`, `ls`, `find`, `grep`,
  `bash`, `todo`, `task` (subagents, read-only ones in parallel),
  `web_fetch`, `web_search` (DuckDuckGo or SearXNG), `skill`.
- `AGENTS.md` from `~/.mh`, the repository root and the current folder.
- Skills, bundled skills (`--install-skills`), custom commands
  (`mh "/review the last commit"`).
- Permissions: `allow` and `deny`, from the config file.
- Sessions: JSONL per folder, `--continue`, `--resume ID`, `--fork`,
  `--no-session`.
- Auth: `auth.toml`, environment variables, `--login`/`--logout anthropic`.
- `--output-schema FILE`.
- Model discovery, kept in `mh-core` for the model switch of the TUI.
- `web_fetch` refuses private addresses, and `web_hosts` in the config
  limits it to the hosts given.
- The symlink checks on skills, commands, bundled skills and private
  files.
- The API keys `mh` holds stay out of reach of commands: they get a
  filtered environment (`PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`,
  `LANG`, `TERM`, `LC_*`, plus `pass_env`), and `mh` makes itself
  non-dumpable so they cannot read its memory. The files of `~/.mh` stay
  readable to them, as there is no sandbox to hide them.

## Command line

```sh
mh "fix the typo in README.md"       # one prompt, text output
git diff | mh "review this"          # standard input appended
mh -c "go on"                        # continue the latest session
mh --resume ID --fork "try another way"
mh --output-schema todo.json "list the TODOs"
mh --login anthropic
mh --install-skills
```

No prompt and no standard input is an error until the TUI exists. Exit
codes: 0 done, 1 the prompt failed, 2 a wrong command line. Ctrl-C stops
the prompt, kills the running commands and saves the session.

## Steps

Port the code from harness, don't rewrite it: copy a module, remove the
sandbox branches, keep its tests and make them pass. Each step ends with
`cargo fmt`, `cargo clippy --workspace --all-targets` and
`cargo test --workspace` clean, and a commit.

1. **Scaffold.** Workspace, the three crates, `AGENTS.md`, CI, license.
2. **mh-tools.** The tools, `ToolContext`, `definitions`, `execute`, with
   the tests of `harness-exec` but the sandbox and proxy ones.
3. **Agent.** All of `mh-core`: agent loop, retry, auth, OAuth, models,
   prompt, sessions, compaction, host tools, skills, commands,
   permissions. `mh-cli` runs one prompt with every option above.
4. **Docs.** README, configuration and architecture, from what was built.

Then `mh-tui`.
