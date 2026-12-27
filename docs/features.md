# Features

## Chat

`mh` with no prompt, in a terminal, opens the terminal UI in full
screen. `--continue`, `--resume ID` and `--fork` open it on a session;
`--resume` without an ID lists the sessions of the folder to pick one.

The UI aims at simplicity and speed: one screen, no windows to manage,
and the whole session always at hand. Its right pane is the history of
the session, from the first prompt on, resumed sessions included: scroll
it to see everything that happened, and click a prompt or a tool call to
show it in the conversation.

- On the left, the conversation: the text of the model in Markdown, its
  thoughts and its tool calls, with their results cropped to 15 lines.
  Consecutive reads and searches show as one group. A `task` shows the
  last 5 calls of its subagent. A click on a cropped result, a group or
  a thought shows it whole; Ctrl-O shows or crops them all. A
  scrollbar on its right tells where it is when it does not fit.
- At start, the logo of `mh` tells the version, the provider of the
  model and where its credentials come from (a warning when there are
  none), the `AGENTS.md` files, custom commands and skills in use, and
  whether the session is new or continued. It shows in the middle until
  the first prompt, then above the conversation; `/new` and `/resume`
  leave only the version.
- On the right, a tree of the turns and their tool calls, the calls of a
  subagent under its `task`, or `History empty` until the first prompt.
  It follows the new calls, unless scrolled up, with a scrollbar on its
  right when it does not fit. A terminal narrower than 90 columns hides
  it. A click on a node shows it at the top of the conversation; a click
  on the fold mark of a turn hides its calls. The plan of the last
  `todo` call stays at the top of the tree until all of it is done. In a
  forked session, a `⑂ fork of ID` row tells where the turns of the copy
  start.
- Under the conversation, the prompt and a status line: the model, its
  thinking effort and the context used. The effort is a brain wave
  (`∿∿───`), flat when off, that gets longer and goes from white to red
  as the effort grows. While the agent works, an activity line over the
  prompt tells for how long and the tokens the model wrote; a prompt of
  a second or more ends with
  `Worked for 12s · 3 tools · ↓ 1.2K tokens`.
- The terminal title tells what the agent does (`mh: Thinking`,
  `mh: Running`, `mh: Question`), and is `mh` when idle. The title from
  before comes back on exit, in the terminals that keep it.
- The colors are those of Tokyo Night, whatever the colors of the
  terminal; `theme = "light"` in the config file picks its Day variant,
  for a light terminal.
- With `notify = true` in the config file, `mh` rings the terminal bell
  when a prompt that ran for 10 seconds or more ends or asks a question.
  Terminals that take OSC 777 (foot, Ghostty, WezTerm, …) also show a
  desktop notification telling why (`Prompt done`, `Prompt failed`,
  `Question waiting`).
- Enter sends the prompt; Shift-Enter, Alt-Enter or Ctrl-J starts a new
  line. Up and Down past the first and last lines bring back the prompts
  sent before, kept in `~/.mh/history`. While the agent works, what you
  send waits under the activity line and joins the conversation before
  the next request to the model. What has not joined when the prompt ends
  goes back to the prompt.
- `/` lists the [commands](#commands), then the custom commands and the
  skills, as `@` lists the files. A prompt brought back with Up or Down
  opens no list until you edit it.
- `@` lists the files of the folder that match what follows, but the
  ones git ignores and the hidden ones: the arrows pick one, Tab or Enter
  puts it in the prompt, Esc closes the list. The files a prompt names
  with `@path` are attached to it, as with one prompt.
- Ctrl-V pastes the image of the clipboard, read with `wl-paste` on
  Wayland or `xclip` on X11, as `[Image #1]` in the prompt. It goes to the
  model with the prompt, unless you delete its name.
- `!command` runs a shell command as `bash` runs those of the model, and
  shows it in the conversation; the model does not see it. It waits for
  the prompt that runs to end.
- Esc stops the prompt. Ctrl-C stops it too, and clears the prompt when
  idle; it never quits. Ctrl-D quits when the prompt is empty. On
  quitting, the last answer of the model stays in the terminal, as its
  Markdown text.
- Tab moves between the prompt, the conversation and the tree. In the
  conversation, the arrows pick a call and Enter shows it whole; in the
  tree, Enter goes to the node picked and Space folds its turn. PageUp
  and PageDown scroll.
- Ctrl-F searches the conversation, ignoring case, in what it shows:
  Ctrl-O first to search the cropped results whole. The prompt takes
  the text to find, the view goes to the last match, Up or Enter goes to
  the one above and Down to the one below, and the status line tells
  which one of how many, as `3/12`. Esc closes the search.
- Shift-Tab turns plan mode on or off between prompts. In plan mode the
  model looks around with the tools that change nothing, may ask you
  questions, and answers with a plan; the others are refused. The first
  prompt after it tells the model it may now change things.
- A question of the model (`ask_user`), or a call waiting for your
  approval (the `ask` permission), shows over the prompt with its
  answers: pick one with the arrows and Enter, or type another.
- A drag selects text and copies it to the clipboard through the
  terminal (OSC 52). Ctrl-C copies the selection again and clears it, and
  the status line tells `copied` after the context for 1.5 seconds; it
  stops or clears the prompt only when nothing is selected. Shift and a
  drag uses the selection of the terminal.
- The session is saved after each prompt, even a stopped one.

### Commands

A command runs once the prompt that runs ended. Enter on a command typed
whole runs it; on a part, it completes the one picked.

| Command             | What it does                                                           |
| ------------------- | ---------------------------------------------------------------------- |
| `/model [name]`     | Switch the model, or pick one of those the providers set up list       |
| `/thinking [level]` | Set the thinking effort, or show it with the ones the model takes      |
| `/resume [id]`      | Go on with a session of the folder, or pick one                        |
| `/new`              | Start a new session                                                    |
| `/fork`             | Go on in a copy of the session, which stays as it was                  |
| `/compact [focus]`  | Sum up the conversation, keeping `focus` in mind                       |
| `/retry`            | Send the last prompt again, without what it led to                     |
| `/undo`             | Put the files back as they were before the last prompt, and drop it    |
| `/copy`             | Copy the last answer to the clipboard                                  |
| `/export [path]`    | Write the conversation as Markdown, by default to `mh-<session>.md`    |
| `/remember <text>`  | Add a line to the `AGENTS.md` of the project, or yours with `--global` |
| `/status`           | Show the model, the session, the context and the tokens used           |
| `/help`             | Show the commands and the keys                                         |
| `/quit`             | Leave `mh`                                                             |

`/name` runs the custom command `name`, or asks for the skill `name`;
one named as a command of `mh` cannot run, with a warning at start.

`/undo` works from a copy of the files of the folder taken at start, as
`git` lists them but with the ones not committed, and what differs from
it before each of the last 10 prompts. It lists the files it would
delete, restore or create, and asks before it does. A file too large
(over 1 MiB, or past 64 MiB in all), not text, or older than the prompt
but left out of the copy stays as it is, and is named. It goes through
no symbolic link: one left in place of a folder makes its files fail.
The checkpoints go with the conversation: `/new`, `/resume` and a
compaction forget them.

## Running a prompt

Otherwise `mh` runs one prompt, then exits. The prompt is the arguments,
then what standard input holds when it is not a terminal, after a blank line.
Standard input must be UTF-8 text of at most 4 MiB:

```sh
mh "fix the typo in README.md"
git diff | mh "review this"
mh < task.md
```

- The text of the model goes to standard output as it comes. Each tool
  call shows as one line, `→ bash {"command":"cargo test"}`, and its
  result as another, `← {"exit_code":0,...}`: their first line, up to 120
  characters.
- Notices go to standard error: retries, compactions, a reply cut at the
  token limit, warnings about skills and commands.
- `@path` in the prompt attaches the file, read as the `read` tool reads
  it, images included; up to 10 files. A word that names no file stays a
  word.
- Exit codes: 0 when the prompt ended well, 1 on any error (the prompt
  failed, no prompt, a wrong config), 2 on a wrong command line, and 128
  plus the signal when one stopped it.
- Ctrl-C, `SIGTERM` or `SIGHUP` stops the prompt, kills the commands it
  runs and saves the session so far. A second signal exits at once.

### Structured answers

`--output-schema FILE` makes the answer a JSON value matching the JSON
Schema in `FILE`. The schema is added to the prompt and the answer is
checked: `mh` asks once more with what is wrong, then fails with exit
code 1. Only the value is printed, on one line, without the text or the
tool calls; the notices still go to standard error:

```sh
mh --output-schema todo.json "list the TODOs" | jq .
```

The keywords checked are `type`, `enum`, `const`, `properties`,
`required`, `additionalProperties`, `items`, `minItems`, `maxItems`,
`minimum`, `maximum`, `minLength`, `maxLength`, `anyOf`, `oneOf` and
`allOf`, plus the annotations `$schema`, `$id`, `$comment`, `title`,
`description`, `default` and `examples`, which constrain nothing. A
schema using any other, such as `$ref` or `pattern`, is refused, so that
no answer passes a rule nobody checked. The schema file is at most
256 KiB.

## Agent

- Streaming replies, with configurable thinking effort.
- Rate limits, overloaded servers, timeouts, server errors and dropped
  connections are retried up to five times with exponential backoff (1 s
  to 16 s). A `Retry-After` of up to 60 s is honored; a longer one fails
  at once.
- Consecutive calls of read-only tools (`read`, `ls`, `find`, `grep`, and
  read-only tasks) run in parallel.
- The same call made 3 times in a row is refused, so a stuck model does
  not loop.
- `AGENTS.md` instructions are loaded from `~/.mh/AGENTS.md`, then from
  every folder from the root of the git repository down to the current
  folder, or the current folder alone outside a repository. A symlinked
  `AGENTS.md` is followed. Each file is read up to 64 KiB, and all of
  them up to 256 KiB.
- Skills: folders with a `SKILL.md` in `~/.mh/skills`. Only each skill's
  name and description are in the system prompt; the model loads the rest
  with the `skill` tool when a task needs it. See [Skills](#skills).
- Any provider supported by `genai`: the model name picks it, such as
  `deepseek-chat`, `claude-sonnet-4-5` or `ollama::qwen2.5-coder`.

## Sessions

- Sessions are saved as JSONL, one folder per working folder, in
  `~/.mh/sessions`. They are appended to as they go, and rewritten without
  the replaced messages on compaction (but the first, which names the
  session), so long ones stay small enough to resume.
- `--continue` goes on with the latest session of the folder,
  `--resume ID` with any of them, and `--resume` alone lets you pick it
  in the terminal UI. A resumed session keeps its model and
  thinking effort, unless `--model` or `--thinking` asks for another;
  `MH_MODEL` applies to new sessions only.
- `--fork` goes on in a copy of the session, so you can try another
  direction: the session it copies stays as it was. Only the conversation
  is copied, not the files.
- `--no-session` reads and writes no session.
- The conversation is compacted when the prompt tokens reach
  `auto_compact_tokens` (100K by default): the model sums it up, and the
  summary replaces it. This may happen after the answer, just before `mh`
  exits.
- When the provider refuses a request as larger than the context window,
  the outputs and images of old tool calls are replaced by a short note,
  and the turn is asked again; those of the last turn stay. The session
  file keeps them whole.

## Tools

`read`, `write`, `edit`, `ls`, `find`, `grep`, `bash`, `todo`, `task`,
`web_fetch`, `web_search` and `skill`, plus `ask_user` in the terminal
UI. They run in the `mh` process, as
you.

- `read` hands PNG, JPEG, GIF and WebP images (up to 3.5 MB) to the model.
  They are not saved in the session.
- `edit` applies changes atomically and returns the number of
  replacements. Its diff is saved in the session, for the terminal UI to
  show.
- `edit` and `write` refuse a file that changed since the model last read
  or wrote it in this run, for example one you saved in your editor
  meanwhile: the model has to read it again first, so your change is not
  lost.
- `bash` returns cleaned output with a timeout and line limits. Its
  commands get a filtered environment, without your API keys: see
  [Environment of commands](configuration.md#environment-of-commands).
  In the terminal UI it may start a command in the background, such as a
  dev server: it keeps running across prompts, writes its output to a
  file, and stops when `mh` exits.
- `grep` shows matching lines with optional context, or only the paths of
  the matching files.
- `todo` keeps the plan of a multi-step task.
- `task` hands a part of the work, such as a wide search, to a subagent: a
  conversation of its own with the same model and tools, starting from the
  prompt the model writes. Only its answer comes back, so what it read
  along the way does not fill the main conversation. Subagents start no
  subagent, and have no `todo`. A task marked `read_only` only gets the
  tools that change nothing (`read`, `ls`, `find`, `grep`, `web_fetch`,
  `web_search`, `skill`); up to 4 of those asked together run at the same
  time. Other tasks run one at a time.
- `web_fetch` reads a web page as Markdown (or raw with `raw: true`),
  24 KiB at a time, from a page of at most 5 MiB. It reaches public
  addresses only, unless hosts are listed in `web_hosts`: then it reaches
  only those and their subdomains, private addresses included. This
  limits `web_fetch`, not the commands of `bash`.
- `web_search` returns the titles, URLs and snippets of up to 10 results.
  It asks DuckDuckGo, or the SearXNG instance set with `searxng_url`.
- `skill` returns the `SKILL.md` of a skill and its folder, up to 64 KiB.
  It is offered when there are skills.
- Tool results are bounded JSON, with `{"error": "..."}` responses so the
  model recovers instead of derailing.

## Permissions

Every tool runs without asking unless the `[permissions]` section of the
config file says otherwise:

```toml
[permissions]
ask = ["bash", "write", "edit"]
deny = ["web_search"]
```

- `deny`: the model does not get the tool.
- `ask`: in the terminal UI, each call waits for your answer: Yes, Always
  in this session, or No. Another answer refuses the call and tells the
  model why. With one prompt nobody answers, so these tools are not
  offered.
- `allow`: the tool runs, which is the default.

`*` names every tool, but `ask = ["*"]` leaves out `ask_user`. A tool in
several lists follows `allow`, then `deny`, so `deny = ["*"]` with
`allow = ["read", "grep"]` gives these two only. An unknown tool name is
an error. For other permissions in one run, such as a script that must not
run commands, give another file with `--config`.

This is a convenience, not a boundary: `mh` has no sandbox, and a command
the model runs can do what you can.

## Skills

A skill is a folder holding a `SKILL.md`, and any scripts or documents it
needs. Its front matter names and describes it:

```markdown
---
name: release-notes
description: Write release notes from the git log. Use when asked for a changelog.
---

Run `scripts/collect.sh <tag>` and group the commits by crate...
```

The name is up to 64 lowercase letters, digits and hyphens, neither
starting nor ending with a hyphen. The front matter must fit in the first
8 KiB. Skills come only from `~/.mh/skills`, which you control: projects
cannot bring their own. The first 100 skill folders by name are read;
`mh` warns about a bad front matter and about too many folders. Neither
`~/.mh/skills`, a skill folder nor its `SKILL.md` may be a symlink, so
only what you put there is used: a symlink is skipped.

The model loads a skill with the `skill` tool when a request matches its
description. Or ask for one by name, with the task after it: the system
prompt tells the model that `/<name>` asks for that skill.

```sh
mh "/release-notes since v0.1, only user-visible changes"
```

### Bundled skills

`mh` comes with the skills in the [`skills`](../skills) folder of this
repository, installed only when you ask:

```sh
mh --install-skills
```

`~/.mh/skills/.bundled` records a hash of each `SKILL.md` installed.
Running `mh --install-skills` again adds the missing skills and updates the
ones you did not change; one you edited is kept, and the new version is
written beside it as `SKILL.md.new`. Once installed, `mh` warns when it
comes with new or newer skills.

They include:

- `mentor`, which questions your plan before agreeing, gives hints instead
  of solutions, and reviews what you wrote.
- `study`, which teaches a topic or a codebase one step at a time.
- `init`, which reads the project and writes its `AGENTS.md`: how to
  build, test and format it, where the code lives and the conventions it
  follows.
- `concise`, which keeps replies short and plain.

To bundle another skill, add its folder, holding a `SKILL.md` whose name is
the folder's, to `skills/`: the build picks up every folder there. Only
the `SKILL.md` of a bundled skill is built in, not other files.

## Custom commands

A custom command is a prompt you send often, kept in
`~/.mh/commands/<name>.md`. `/<name> [args]` sends its text, with each
`$ARGUMENTS` replaced by the arguments; without `$ARGUMENTS`, the
arguments are appended after a blank line. An optional front matter
describes it:

```markdown
---
description: Review a change for bugs
---

Review $ARGUMENTS for bugs and missing tests. Do not edit any file.
```

```sh
mh "/review the last commit"
git diff | mh /review
```

The prompt is expanded before it is sent, so the conversation holds the
full text.

The name is up to 64 lowercase letters, digits and hyphens. Commands come
only from `~/.mh/commands`, which you control: projects cannot bring their
own, and neither the folder nor a command file may be a symlink: a
symlink is skipped. The first 100 files by name, of at most 32 KiB, are
read; `mh` warns about a bad name or front matter, a file too large,
and too many files. A custom command wins over a skill of the same
name, with a warning on every run.
