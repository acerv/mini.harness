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
```

An unknown key, an empty model, or an unknown tool in `[permissions]` is
an error, so a typo does not go unnoticed.

Only the model and the thinking effort have options too, as they change
from one run to the next. For the rest, give another file with
`--config`, for example for a script that must not run commands:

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

`*` names every tool, and a tool in several lists follows `allow`,
then `deny`: see [Permissions](features.md#permissions). `web_hosts` limits `web_fetch`
only, not `web_search` nor the commands of `bash`.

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
| `--output-schema FILE`                  | Make the answer a JSON value matching the JSON Schema in this file, see [features](features.md) |
| `--login PROVIDER`, `--logout PROVIDER` | Log in to or out of a subscription (`anthropic`), then exit                                     |
| `--install-skills`                      | Install the bundled skills in `~/.mh/skills`, or update the ones you did not change, then exit  |

`--model` and `--thinking` win over the config file. A resumed session
keeps its own model and thinking effort, unless `--model` or
`--thinking` names another.

## Environment variables

| Variable    | What it does                                                                        |
| ----------- | ----------------------------------------------------------------------------------- |
| `MH_MODEL`  | Model of a new session, like `--model`, which wins over it; it wins over the config |
| `MH_CONFIG` | Config file to read, like `--config`; it must exist                                 |

## Environment of commands

Commands, those of `bash` and those of subagents, get only `PATH`, `HOME`,
`USER`, `LOGNAME`, `SHELL`, `LANG`, `TERM` and the `LC_*` variables, plus
the ones `pass_env` names. So the API keys in the environment of `mh`,
such as `DEEPSEEK_API_KEY`, stay out of their reach.

`mh` also makes itself non-dumpable at start: a command running as you
cannot read its memory through `/proc` or `ptrace`, where the keys and
tokens it loaded live.

This does not hide files: with no sandbox, a command can read
`~/.mh/auth.toml` and `~/.mh/oauth.toml` as you can. Keys kept only in
the environment of `mh` are the ones out of reach.

## API keys

Provider credentials go in `~/.mh/auth.toml`, keyed by the provider name.
Each entry sets `api_key`, `endpoint`, or both:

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
