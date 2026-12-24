# Architecture

The repository is a Cargo workspace with three crates:

| Crate      | Responsibility                                                                                    |
| ---------- | ------------------------------------------------------------------------------------------------- |
| `mh-tools` | The tools: `read`, `write`, `edit`, `ls`, `find`, `grep`, `bash`, `todo`, and their dispatch      |
| `mh-core`  | Agent loop, retry, auth, OAuth, models, prompt, sessions, compaction, skills, commands, web tools |
| `mh-cli`   | A library and the `mh` binary: options, config, sessions on disk, one prompt                      |

`mh-tools` knows nothing of models: `definitions` describes the tools,
and `execute` runs a call with a `ToolContext`, which holds the working
folder, the files the model has seen and how `bash` runs its commands
(`BashContext`: environment, output files, background jobs).

`mh-core` holds the tools that need more than the file system: `task`,
`web_fetch`, `web_search` and `skill`, and the agent that calls them all.
The agent is a plain state machine. It keeps the conversation as a
`ChatRequest`, reports progress through a borrowed `Event` callback, and
runs tool calls in its own process. This keeps the output and the
persistence out of the core loop: `mh-cli` prints the events and saves
them, and the terminal UI will draw them.

A subagent, started by the `task` tool, is a second agent with an empty
conversation that shares the `ToolContext` of the first. Its history is
dropped once it answered, and only the answer joins the conversation that
is saved. Read-only subagents can run at the same time; the others run
alone, so two subagents never change the project together.

`mh-cli` is a library too, so that the terminal UI can reuse its session
saving, statistics, signal handling and the protection of the API keys.

## Design choices

- Linux only.
- No sandbox: tools run as you, in the `mh` process. Commands get a
  filtered environment, and `mh` is non-dumpable, so the API keys stay out
  of their reach.
- Tool results are bounded JSON, so one noisy command cannot flood the
  model context.
- Sessions are JSONL files, one folder per working folder, appended to and
  rewritten on compaction.
- Few dependencies: small code of our own replaces `chrono`, `fnv`,
  `scopeguard` and `thiserror`, and `rustix` replaces `nix`.
