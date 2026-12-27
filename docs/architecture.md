# Architecture

The repository is a Cargo workspace with five crates:

| Crate        | Responsibility                                                                                                 |
| ------------ | -------------------------------------------------------------------------------------------------------------- |
| `mh-tools`   | The tools: `read`, `write`, `edit`, `ls`, `find`, `grep`, `bash`, `todo`, and their dispatch                   |
| `mh-core`    | Agent loop, retry, auth, OAuth, models, prompt, sessions, compaction, permissions, skills, commands, web tools |
| `mh-cli`     | The front end: options, config, one prompt, session saving                                                     |
| `mh-tui`     | The `mh` binary and the terminal UI                                                                            |
| `mh-sandbox` | A library confining a process to a project folder; it uses no other crate of ours                              |

`mh-tools` knows nothing of models: `definitions` describes the tools,
and `execute` runs a call with a `ToolContext`, which holds the working
folder, the files the model has seen and how `bash` runs its commands
(`BashContext`: environment, a hook run before each command, output
files, and background jobs with the switch that offers them). `todo`
keeps no state: the model sends the whole plan each time.

`mh-core` holds the tools that need more than the file system: `task`,
`ask_user`, `web_fetch`, `web_search` and `skill`, and the agent that
calls them all. The agent keeps the conversation as a `ChatRequest`,
reports progress through a borrowed `Event` callback, and runs the calls
of `mh-tools` through an `Executor`. This keeps the output and the
persistence out of the core loop: `mh-cli` prints the events and saves
them, and `mh-tui` draws them.

The `Executor` runs a call in this process or, with `--sandbox`, sends it
to a worker: a second `mh`, started with the hidden `--tool-worker`, which
enters the sandbox and then exchanges one JSON message per line with the
first over standard input and output. The worker holds the `ToolContext`,
and so the background jobs; it ends when its input closes, and one that
died is started again at the next call. The first `mh` keeps the keys, the
model and the UI, and does not trust what the worker sends: a line larger
than 8 MiB ends it.

`mh-sandbox` confines the process that calls `Sandbox::enter`, and all it
starts, for good. Namespaces make every mount read-only but the project,
empty the home and `/tmp`, and cut the network; Landlock denies reading
what was not granted, and signals to other processes. Each covers what
the other cannot: Landlock alone lets a process change the mode of any
file of yours, and mounts alone let it read them. In the project,
`.git/hooks` and `.git/config` stay read-only, as git runs commands from
them. Worktrees and submodules, whose repository is elsewhere, are
refused.

A subagent, started by the `task` tool, is a second agent with an empty
conversation that shares the `Executor` of the first, without `task`,
`todo` and `ask_user`. Its history is dropped once it answered, and only
the answer joins the conversation that is saved; its tool calls and
their results are reported as events naming the `task` call, for the UI
only. Up to 4 read-only subagents run at the same time; the others run
alone, so two subagents never change the project together.

A forked session records in its header the session it copies and how
many messages it copied, so the UI can tell where the copy starts. A
compaction rewrites them and drops the count; going back to an earlier
prompt keeps it while the copied messages stay.

`mh-cli` is a library, so that the terminal UI can reuse its session
saving, statistics, signal handling and the protection of the API keys.
Its `main` reads the command line and runs one prompt, or hands the
agent to the function `mh-tui` gives it when there is no prompt and a
terminal on both ends: `mh-tui` holds the `mh` binary, and `mh-cli`
does not know about the UI. The session files themselves are written by
`mh-core`.

`mh-tui` keeps the conversation as turns of steps, built from the
events, and draws everything from it at each frame: the rows of the
conversation cut to the width, the Markdown of a text rendered again
only when it changes, and the rows of the tree. The search looks in
these rows. The styles are those of Tokyo Night; the light theme turns
the colors of each drawn frame into those of its Day variant, so that
the styles are written once.

In `mh-tui`, `/undo` takes a copy of the files of the folder at start,
on a thread of its own, then a checkpoint before each prompt: what
differs from the copy then. A checkpoint goes with the conversation it
was taken in, told by its length and a hash of its last message, so that
the ones of prompts sent again or compacted away are dropped. Files are
put back through `openat` from the folder down, never through a
symbolic link.

## Design choices

- Simplicity and speed first: a feature has to be worth the code it
  takes.
- Linux only.
- The sandbox is a choice: by default tools run as you, in the `mh`
  process. The API keys it holds stay out of reach of commands, see
  [Environment of commands](configuration.md#environment-of-commands).
- The sandbox confines the tools, not `mh`: it needs the network and the
  keys, which the tools must not have.
- Tool results are bounded JSON, so one noisy command cannot flood the
  model context.
- Few dependencies: small code of our own comes before a crate, and a
  crate already built for another, as `aws-lc-rs` for rustls, before a
  new one.
