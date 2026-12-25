# mini.harness

A small coding agent for the terminal, for Linux. `mh` chats in a
terminal UI, or runs one prompt with the tools a coding agent needs, then
exits.

Its main features are simplicity and speed: little code, few
dependencies, one process, and a UI that shows the work as it happens.
The right pane of the UI holds the history of the whole session, every
prompt with the tool calls it led to, which you scroll through and click
to go back to any point of the conversation.

It restarts [harness](https://github.com/acerv/kluis) without the sandbox:
tools run as you, in the `mh` process. See the [plan](docs/plan.md) for
what comes next.

- A full-screen terminal UI: the conversation in Markdown, the tree of
  the session, search, the mouse, and the dark or light colors of Tokyo
  Night. See [Chat](docs/features.md#chat).
- The tools a coding agent needs: read, search and edit files, run
  commands, hand work to subagents, search the web and fetch pages. See
  [Tools](docs/features.md#tools).
- Sessions you can continue, resume or fork, compacted as they grow.
- Skills, bundled ones included, and custom commands.
- One short config file, with options for the model and the thinking
  effort.
- Any provider supported by `genai`, plus a Claude subscription login.

## Install

`mh` needs Linux and a recent stable Rust toolchain.

```sh
cargo install --path mh-tui
export DEEPSEEK_API_KEY="sk-..."
```

## Usage

```sh
mh                                             # chat in the terminal UI
mh "fix the typo in README.md"                 # one prompt
git diff | mh "review this"                    # standard input appended
mh -c "now add a test"                         # continue the latest session
mh --resume ID --fork "try another way"        # go on in a copy of a session
mh --output-schema todo.json "list the TODOs"  # a JSON value matching a JSON Schema
mh --model ollama::qwen2.5-coder "explain this function"
mh --login anthropic                           # use a Claude subscription instead
mh --install-skills                            # install the skills that come with mh
```

Settings live in `~/.mh/config.toml`:

```toml
[generic]
model = "ollama::qwen2.5-coder"  # a local model, no API key needed
thinking = "medium"              # default, off, low, medium, high, xhigh or max
pass_env = ["CC", "CFLAGS"]      # also passed to commands

[permissions]
deny = ["web_search"]            # tools the model does not get
```

All settings are listed in [Configuration](docs/configuration.md).

## Security model

There is no sandbox. The model can read, change and run what you can, and
reach any address through `bash`. Use `mh` on projects you trust, and
review what it changes like any patch: build scripts, Makefiles,
`.cargo/config.toml`, `package.json` scripts and git hooks run as you when
you build, test or commit.

`mh` keeps the API keys of its environment and memory from the model's
commands: they get a filtered environment, and `mh` makes itself
non-dumpable. Files are another matter: a command can read
`~/.mh/auth.toml` and `~/.mh/oauth.toml` like any file of yours. See
[Environment of commands](docs/configuration.md#environment-of-commands).

## Documentation

- [Configuration](docs/configuration.md): settings, options, environment
  variables and API keys
- [Features](docs/features.md): chat, running a prompt, agent, sessions,
  tools, permissions, skills and commands
- [Architecture](docs/architecture.md): crates and design choices
- [Plan](docs/plan.md): what mini.harness keeps from harness, and what
  comes next

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
