# Configuration

`mh` reads `~/.mh/config.toml`. When the file is missing, the first prompt
creates it with the default model and empty lists. With every key set, it
looks like this:

```toml
[generic]
model = "deepseek-chat"
thinking = "medium"
auto_compact_tokens = 100000
searxng_url = "https://searx.example.org"
web_hosts = ["docs.rs", "github.com"]
pass_env = ["CC", "CFLAGS"]
notify = true
theme = "light"

[permissions]
deny = ["web_search"]

[sandbox]
enabled = true
read = ["~/.gitconfig", "~/.rustup"]
write = ["~/.cache/ccache"]
network = true
```

An unknown key, an empty model, an unknown tool in `[permissions]`, or a
relative path in `[sandbox]` is an error, so a typo does not go unnoticed.

Only the model, the thinking effort and the sandbox have options too. For
the rest, give another file with `--config`:

```sh
mh --config ~/.mh/review.toml "review the last commit"
```

## Settings

| Key                           | What it does                                                                                   | Default         |
| ----------------------------- | ---------------------------------------------------------------------------------------------- | --------------- |
| `generic.model`               | Model to use, like `--model`                                                                   | `deepseek-chat` |
| `generic.thinking`            | Thinking effort, like `--thinking`: `default`, `off`, `low`, `medium`, `high`, `xhigh`, `max`  | `default`       |
| `generic.auto_compact_tokens` | Compact the conversation at this many prompt tokens (`0` disables)                             | `100000`        |
| `generic.searxng_url`         | Base URL of a SearXNG instance for `web_search`, with its JSON format on                       | DuckDuckGo      |
| `generic.web_hosts`           | Only hosts `web_fetch` reaches, with their subdomains and private addresses; bare host names   | any public host |
| `generic.pass_env`            | Environment variables passed to commands, on top of the [usual ones](#environment-of-commands) | none            |
| `generic.notify`              | Ring the terminal bell when a prompt that ran for 10 seconds or more ends or asks a question   | `false`         |
| `generic.theme`               | Colors of the terminal UI: `dark` (Tokyo Night) or `light` (Tokyo Night Day)                   | `dark`          |
| `permissions.allow`           | Tools that run without asking, which every tool does unless `ask` or `deny` lists it           | all tools       |
| `permissions.ask`             | Tools that wait for an approval; not offered without a terminal UI                             | none            |
| `permissions.deny`            | Tools the model does not get                                                                   | none            |
| `sandbox.enabled`             | Always run the tools in the [sandbox](#sandbox), like `--sandbox`                              | `false`         |
| `sandbox.read`                | In the sandbox, paths the tools also read and run                                              | none            |
| `sandbox.write`               | In the sandbox, paths the tools also change; they must exist                                   | none            |
| `sandbox.network`             | In the sandbox, let commands use the network                                                   | `false`         |

See [Permissions](features.md#permissions) for `*` and for a tool in
several lists. `web_hosts` limits `web_fetch` only, not `web_search` nor
the commands of `bash`.

## Sandbox

`mh --sandbox` starts a second `mh`, which confines itself to the project
and runs the tools: `read`, `write`, `edit`, `ls`, `find`, `grep` and
`bash`, as well as the commands you run with `!` and the files you mention
with `@`. The project is the repository that holds the working folder, or
the working folder when there is none. There:

- The tools change only the project, and in its `.git` neither the hooks
  nor the config, which can make `git` run commands.
- They read the system, such as `/usr` and `/etc`, and the skills in
  `~/.mh/skills`. The rest of the home is missing, and what they write
  there or in `/tmp` is lost at the end.
- Commands have no network.

With `enabled = true` in `[sandbox]`, the tools always run there, without
the option. No option turns it off: give another file with `--config`.

The other keys of `[sandbox]` open more. For Rust projects and commits,
this lets `cargo` build offline and `git` know who you are:

```toml
[sandbox]
read = [
  "~/.gitconfig",
  "~/.rustup",
  "~/.cargo/bin",
  "~/.cargo/registry",
  "~/.cargo/git",
]
```

Paths start with `/` or `~/`. Name only what is needed: all of `~/.cargo`
could include the tokens in its `credentials.toml`. A missing path is
skipped in `read`, and an error in `write`.

The model, the web tools, skills, sessions and `/undo` stay in the first
`mh`, out of the sandbox and with the API keys. `mh` stops when the
sandbox cannot be set up, and never runs the tools without it instead.
This happens when:

- The kernel is older than Linux 6.12, or the system does not let users
  create namespaces, as on [Ubuntu](#ubuntu).
- The project is a git worktree or a submodule, whose repository is
  elsewhere.
- The project, or a path of `[sandbox]`, holds `~/.mh` or its keys, as
  your home does.

What it does not stop:

- What the model leaves in the project runs as you when you build, test or
  commit out of the sandbox, so review it first.
- `web_fetch` and `web_search` can send out what the model read. Put them
  in `ask` or `deny` of `[permissions]` to prevent it.
- Commands can see that a path exists and the command lines of your other
  processes, and use up memory and disk.

### Ubuntu

From 23.10 on, AppArmor keeps the programs of users from creating the
namespaces the sandbox needs. This allows them until the next boot:

```sh
sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0
```

To keep it, write the setting in a file of `/etc/sysctl.d`. It lifts the
restriction for every program, not for `mh` alone: Ubuntu has it because
namespaces give programs more of the kernel to attack.

## Command-line options

| Option                                  | What it does                                                                                    |
| --------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `PROMPT...`                             | The prompt; standard input is appended                                                          |
| `--model NAME`                          | Model to use; its name picks the provider                                                       |
| `--thinking LEVEL`                      | Thinking effort                                                                                 |
| `-c`, `--continue`                      | Continue the latest session in this folder                                                      |
| `-r`, `--resume [ID]`                   | Resume the session ID of this folder, a prefix being enough; without, pick it in the UI         |
| `--fork`                                | With `--continue` or `--resume`, go on in a copy of the session and leave the session as it is  |
| `--no-session`                          | Do not read or write session files                                                              |
| `--config PATH`                         | Config file to read; unlike the default one, it must exist                                      |
| `--sandbox`                             | Run the tools in a [sandbox](#sandbox): they change only the project, offline                   |
| `--output-schema FILE`                  | Make the answer a JSON value matching the JSON Schema in this file, see [features](features.md) |
| `--login PROVIDER`, `--logout PROVIDER` | Log in to or out of a subscription (`anthropic`), then exit                                     |
| `--install-skills`                      | Install the bundled skills in `~/.mh/skills`, or update the ones you did not change, then exit  |

`--model` and `--thinking` win over the config file and over what a
resumed session used.

## Environment variables

| Variable    | What it does                                                            |
| ----------- | ----------------------------------------------------------------------- |
| `MH_MODEL`  | Model of a new session; it wins over the config file, `--model` over it |
| `MH_CONFIG` | Config file to read, like `--config`; it must exist                     |

## Environment of commands

Commands, those of `bash` and those of subagents, get only `PATH`, `HOME`,
`USER`, `LOGNAME`, `SHELL`, `LANG`, `TERM` and the `LC_*` variables, plus
the ones `pass_env` names. So the API keys in the environment of `mh`,
such as `DEEPSEEK_API_KEY`, stay out of their reach.

`mh` also makes itself non-dumpable at start: a command running as you
cannot read its memory through `/proc` or `ptrace`, where the keys and
tokens it loaded live.

This does not hide files: a command can read `~/.mh/auth.toml` and
`~/.mh/oauth.toml` as you can, unless it runs in the [sandbox](#sandbox).

## API keys

Provider credentials go in `~/.mh/auth.toml`, keyed by the provider name.
Each entry sets `api_key`, `endpoint`, or both:

```toml
[deepseek]
api_key = "sk-..."

# Custom endpoint, for example a local OpenAI-compatible server.
[genai_1]
endpoint = "http://localhost:8000/v1"
```

`mh` refuses the file when its group or others have any access to it:
`chmod 600 ~/.mh/auth.toml`. It also refuses unknown providers and keys,
and empty values.

Where the key of a provider comes from, first match wins:

1. Its environment variable, such as `DEEPSEEK_API_KEY`, or
   `GENAI_1_API_KEY` for `[genai_1]`.
2. A subscription login.
3. `api_key` in `auth.toml`.

To use a Claude Pro/Max subscription instead of a key, run
`mh --login anthropic`. The login is saved in `~/.mh/oauth.toml`, which
`mh` writes private and refuses otherwise, like `auth.toml`.

## Files

Everything `mh` keeps lives in `~/.mh`:

| Path          | What it holds                                                       |
| ------------- | ------------------------------------------------------------------- |
| `config.toml` | Settings                                                            |
| `auth.toml`   | API keys and endpoints                                              |
| `oauth.toml`  | Subscription logins                                                 |
| `AGENTS.md`   | Instructions for every project                                      |
| `skills/`     | Skills, see [Skills](features.md#skills)                            |
| `commands/`   | Custom commands, see [Custom commands](features.md#custom-commands) |
| `sessions/`   | Conversations, one folder per working folder                        |
| `history`     | The last 200 prompts sent in the terminal UI                        |
