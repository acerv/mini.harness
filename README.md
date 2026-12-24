# mini.harness

A small coding agent for the terminal, for Linux. `mh` runs one prompt with
the tools a coding agent needs, then exits. Tools run as you, with no
sandbox: review what the model does like any patch.

It restarts [harness](https://github.com/acerv/kluis) without the sandbox.
The terminal UI comes next. See the [plan](docs/plan.md).

```sh
mh "fix the typo in README.md"
git diff | mh "review this"
```

| Crate      | Holds                                                    |
| ---------- | -------------------------------------------------------- |
| `mh-tools` | The tools: read, write, edit, ls, find, grep, bash, todo |
| `mh-core`  | Agent loop, auth, sessions, skills, web tools            |
| `mh-cli`   | The `mh` binary                                          |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
