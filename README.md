# mini.harness

A small, fast coding agent for the Linux terminal, with a history tree
and a kernel sandbox. Chat with `mh` in its terminal UI, or give it one
prompt from a script: it reads, edits and runs your code with the model
you choose, hosted or local.

![A failing test explained and fixed in mh, with the history of the session on the right](docs/screenshot.png)

Its main features are simplicity and speed: little code, and a UI that
shows the work as it happens. The sandbox is an option: by default tools
run as you, in the `mh` process.

- A full-screen terminal UI: the conversation on the left, and on the
  right the history of the whole session, to click and go back to any
  prompt or tool call. See [Chat](docs/features.md#chat).
- The tools a coding agent needs: read, search and edit files, run
  commands, hand work to subagents, search the web and fetch pages. See
  [Tools](docs/features.md#tools).
- A sandbox for these tools, with `--sandbox` or always: they change only
  the project, offline. See [Sandbox](docs/configuration.md#sandbox).
- Sessions you can continue, resume or fork, compacted as they grow.
- Skills, bundled ones included, and custom commands.
- One short config file.
- Any provider supported by `genai`, plus a Claude subscription login.

## Install

`mh` needs Linux, Rust 1.96 or later and a C compiler:

```sh
git clone https://github.com/acerv/mini.harness
cd mini.harness
cargo install --locked --path mh-tui
```

Then set the key of your provider, DeepSeek by default, and start it in
your project:

```sh
export DEEPSEEK_API_KEY="sk-..."
mh
```

See [API keys](docs/configuration.md#api-keys) for the other providers.
Local models need no key: `mh --model ollama::qwen2.5-coder`.

The sandbox also needs Linux 6.12 or later, and a system setting on
Ubuntu 23.10 or later: see [Ubuntu](docs/configuration.md#ubuntu).

## Usage

```sh
mh                                             # chat in the terminal UI
mh "fix the typo in README.md"                 # one prompt
mh --sandbox                                   # the tools change only this project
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

By default there is no sandbox. The model can read, change and run what
you can, and reach any address through `bash`. Use `mh` on projects you
trust, and review what it changes like any patch: build scripts,
Makefiles, `.cargo/config.toml`, `package.json` scripts and git hooks run
as you when you build, test or commit.

`mh` keeps the API keys of its environment and memory from the model's
commands: they get a filtered environment, and `mh` makes itself
non-dumpable. Files are another matter: a command can read
`~/.mh/auth.toml` and `~/.mh/oauth.toml` like any file of yours. See
[Environment of commands](docs/configuration.md#environment-of-commands).

With `mh --sandbox`, or `enabled = true` in the `[sandbox]` section of the
config, the kernel confines the tools that use files and run commands:
they change only the project, and reach neither your home, the keys of
`mh` nor the network. The patch still needs the same review, as what it
leaves in the project runs as you later. See
[Sandbox](docs/configuration.md#sandbox) for what to open and what it does
not stop.

## Documentation

- [Configuration](docs/configuration.md): settings, options, environment
  variables and API keys
- [Features](docs/features.md): chat, running a prompt, agent, sessions,
  tools, permissions, skills and commands
- [Architecture](docs/architecture.md): crates and design choices
- [Contributing](CONTRIBUTING.md): bug reports and patches
- [Security](SECURITY.md): how to report a vulnerability

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
