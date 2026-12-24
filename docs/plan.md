# mini.harness plan

mini.harness (`mh`) restarts harness (`kl`, `~/Projects/harness`) without the
sandbox. Tools run in the `mh` process, as the user. The terminal UI,
`mh-tui`, grows step by step; `mh` with a prompt runs it and exits.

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
| `mh-cli`   | the print mode of `harness-tui` | The front end: options, config, one prompt                                                |
| `mh-tui`   | `harness-tui`                   | The `mh` binary and the terminal UI                                                       |
| `mh-mock`  | new                             | `mh-mock`, the layout of the UI on a made-up session, to try it before `mh-tui`           |

`mh-tui` depends on `mh-core` and `mh-cli`, holds the `mh` binary, and
adds the UI, the interactive chat, `/undo` and the session picker.
`mh-cli` is a library, so that `mh-tui` can reuse its command line,
session saving, statistics, signal handling and the protection of the
API keys.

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
- Options of the TUI, until it comes: `-p`/`--print`, `--output-format`,
  `--background-commands`, `--theme`, `--code-theme`, `--notify`.
- Options that repeat a config key, but `--model` and `--thinking`:
  `--auto-compact-tokens`, `--web-host`, `--searxng-url`, `--pass-env`,
  `--allow-tool`, `--ask-tool`, `--deny-tool`, and the variables
  `MH_THINKING` and `MH_AUTO_COMPACT_TOKENS`. They rarely change from one
  run to the next, and `--config` picks another file when they do.
- Refusing to run as root, and gating the web tools behind `--network`:
  the web tools are always offered.
- The symlink check on `AGENTS.md`: a symlinked `AGENTS.md` is followed.
- Direct dependencies: `hakoniwa`, `seccompiler`, `caps`, `indexmap`,
  `openssl-probe`, `libc`; `nix` (now `rustix`); `scopeguard`,
  `thiserror`, `fnv`, `url` and `chrono` (replaced by small code of our
  own); `oauth2`, whose paste login and refresh we do ourselves with
  `reqwest` and the `aws-lc-rs` that rustls already builds, which took
  21 crates out of the build, `chrono` and `thiserror` among them. Some
  still come in through other crates: `fnv` and `indexmap` through `h2`,
  `scopeguard` through `encoding_rs`.
- The OAuth flows no provider uses: the localhost callback and the device
  code. A provider that needs one brings it back.

## What waits for the TUI

- Slash commands, `/undo`, themes, Markdown, `--notify`, the session
  picker (`--resume` without an ID).
- `ask_user` and `ask` permissions: `mh-core` keeps them, but with one
  prompt there is nobody to ask, so these tools are not offered.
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
- `AGENTS.md` from `~/.mh`, and from every folder from the repository
  root down to the current folder.
- Skills, bundled skills (`--install-skills`), custom commands
  (`mh "/review the last commit"`).
- Permissions: `allow`, `ask` and `deny`, from the config file; `ask`
  tools are not offered until the TUI.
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

No prompt and no standard input opens the TUI in a terminal, and is an
error elsewhere. Exit
codes: 0 done, 1 any error, 2 a wrong command line, 128 plus the signal
when one stopped `mh`. Ctrl-C, `SIGTERM` and `SIGHUP` stop the prompt,
kill the running commands and save the session.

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
   permissions. `mh-cli` runs one prompt.
4. **Docs.** README, configuration, features and architecture, from what
   was built.

All four are done. Since then, the options that repeat a config key went,
but `--model` and `--thinking`.

Then `mh-tui`. Its layout is tried first in `mh-mock`, on a made-up
session, in full screen with the mouse:

- On the left, the whole session in the style of harness. Each tool
  result shows its first 15 lines, then `… +N lines`. Only the calls
  with more lines, and the groups of calls, react to the mouse: a click
  anywhere on one, or Enter on the one picked with the arrows, shows it
  whole. Ctrl-O expands or crops them all. A drag selects text and
  copies it.
- On the right, 33 columns wide and down to the bottom, a tree of the
  turns and their tool calls, on the darker background of a side bar,
  behind a line from top to bottom. A click on a node shows it at the
  top of the left pane; a click on the fold mark of a turn hides its
  calls.
- Under the left pane only, the footer of harness: the activity while the agent
  works, the prompt between two rules, and the status line with the
  model, its effort and the context. A prompt plays a made-up answer, to
  see the calls run; Esc stops it.
- The colors and the backgrounds of Tokyo Night, whatever the colors of
  the terminal.

The first `mh-tui` chats with this layout, on the real agent and its
sessions.
