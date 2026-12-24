# Configuration

`mh` reads `~/.mh/config.toml`, and creates it on the first run. Every
setting also has a command-line option: see
[Command-line options](#command-line-options).

```toml
[generic]
model = "deepseek-chat"
thinking = "medium"
auto_compact_tokens = 100000
searxng_url = "https://searx.example.org"
web_hosts = ["docs.rs", "github.com"]
pass_env = ["CC", "CFLAGS"]

[permissions]
allow = ["read", "ls", "find", "grep"]
ask = ["bash", "write", "edit"]
deny = ["web_search"]
```

An unknown key is an error, so a typo does not go unnoticed.

Lists add up with the matching command-line options. `[permissions]`
names tools: see [Permissions](features.md#permissions). `--allow-tool`,
`--ask-tool` and `--deny-tool` replace what the file says, tool by tool.

## Settings

| Key                           | What it does                                                                                   | Default         |
| ----------------------------- | ---------------------------------------------------------------------------------------------- | --------------- |
| `generic.model`               | Model to use                                                                                   | `deepseek-chat` |
| `generic.thinking`            | Thinking effort: `default`, `off`, `low`, `medium`, `high`, `xhigh`, `max`                     | `default`       |
| `generic.auto_compact_tokens` | Compact the conversation at this many prompt tokens (`0` disables)                             | `100000`        |
| `generic.searxng_url`         | SearXNG instance for `web_search`, with its JSON format on                                     | DuckDuckGo      |
| `generic.web_hosts`           | Only hosts `web_fetch` reaches, with their subdomains and private addresses                    | any public host |
| `generic.pass_env`            | Environment variables passed to commands, on top of the [usual ones](#environment-of-commands) | none            |
| `permissions.allow`           | Tools that run without asking                                                                  | all tools       |
| `permissions.ask`             | Tools that wait for an approval; not offered without a terminal UI                             | none            |
| `permissions.deny`            | Tools the model does not get                                                                   | none            |

## Command-line options

Options with a config key take the same values as the key.

| Option                                  | Config key                    | What it does                                                                                    |
| --------------------------------------- | ----------------------------- | ----------------------------------------------------------------------------------------------- |
| `--model NAME`                          | `generic.model`               | Model to use; its name picks the provider                                                       |
| `--thinking LEVEL`                      | `generic.thinking`            | Thinking effort; a resumed session keeps its own unless this is given                           |
| `--auto-compact-tokens N`               | `generic.auto_compact_tokens` | Compact the conversation at this many prompt tokens (`0` disables)                              |
| `-c`, `--continue`                      |                               | Continue the latest session in this folder                                                      |
| `-r`, `--resume ID`                     |                               | Resume the session ID; a prefix of it is enough when only one session starts with it            |
| `--fork`                                |                               | With `--continue` or `--resume`, go on in a copy of the session and leave the session as it is  |
| `--no-session`                          |                               | Do not read or write session files                                                              |
| `--web-host HOST`                       | `generic.web_hosts`           | Let `web_fetch` reach only this host and its subdomains, private addresses included             |
| `--searxng-url URL`                     | `generic.searxng_url`         | Search the web with this SearXNG instance instead of DuckDuckGo                                 |
| `--pass-env NAME`                       | `generic.pass_env`            | Also pass this environment variable to commands                                                 |
| `--allow-tool TOOL`                     | `permissions.allow`           | Let this tool run without asking                                                                |
| `--ask-tool TOOL`                       | `permissions.ask`             | Ask before each call of this tool; without a terminal UI, the tool is not offered               |
| `--deny-tool TOOL`                      | `permissions.deny`            | Do not offer this tool to the model                                                             |
| `--config PATH`                         |                               | Config file to read; unlike the default one, it must exist                                      |
| `--output-schema FILE`                  |                               | Make the answer a JSON value matching the JSON Schema in this file, see [features](features.md) |
| `--login PROVIDER`, `--logout PROVIDER` |                               | Log in to or out of a subscription (`anthropic`), then exit                                     |
| `--install-skills`                      |                               | Install the bundled skills in `~/.mh/skills`, or update the ones you did not change, then exit  |

## Environment variables

| Variable                 | What it does                                         |
| ------------------------ | ---------------------------------------------------- |
| `MH_MODEL`               | Model to use, like `--model`                         |
| `MH_THINKING`            | Thinking effort, like `--thinking`                   |
| `MH_AUTO_COMPACT_TOKENS` | Auto-compact threshold, like `--auto-compact-tokens` |
| `MH_CONFIG`              | Config file to read, like `--config`                 |

An option wins over its variable, which wins over the config file.

## Environment of commands

Commands, those of `bash` and those of subagents, get only `PATH`, `HOME`,
`USER`, `LOGNAME`, `SHELL`, `LANG`, `TERM` and the `LC_*` variables, plus
the ones named with `--pass-env` or `pass_env`. So the API keys in the
environment of `mh`, such as `DEEPSEEK_API_KEY`, stay out of their reach.

`mh` also makes itself non-dumpable at start: a command running as you
cannot read its memory through `/proc` or `ptrace`, where the keys and
tokens it loaded live.

This does not hide files: with no sandbox, a command can read
`~/.mh/auth.toml` and `~/.mh/oauth.toml` as you can. Keys kept only in
the environment of `mh` are the ones out of reach.

## API keys

Provider credentials go in `~/.mh/auth.toml`, keyed by the lowercase
provider name. Each entry may set `api_key` and/or `endpoint`:

```toml
[deepseek]
api_key = "sk-..."

[anthropic]
api_key = "sk-ant-..."

[openai]
api_key = "sk-..."

# Custom endpoint, for example a local OpenAI-compatible server.
[genai_1]
endpoint = "http://localhost:8000/v1"
```

`mh` refuses the file when its group or others have any access to it:
`chmod 600 ~/.mh/auth.toml`. Environment variables
such as `DEEPSEEK_API_KEY` still take precedence, and an OAuth login takes
precedence over `api_key`.

To use a Claude Pro/Max subscription instead of a key, run
`mh --login anthropic`. The login is saved in `~/.mh/oauth.toml`.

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
