# stockade

> **Unofficial fork of [herdr](https://github.com/herdrdev/herdr).** Not affiliated with or supported by the herdr authors. Use the official project if you want the supported build.

stockade is a terminal workspace manager for coding agents (a Rust TUI with a server-owned runtime), forked so we can carry changes the upstream project does not accept from third parties: TUI behaviour, runtime internals and agent integrations.

Status: early. Releases are published for Linux, but the fork is still being set up.

## Install

You need Linux on x86_64 or aarch64, and `curl`. Download the install script and run it:

```sh
curl -fsSL -o install-stockade.sh \
  https://raw.githubusercontent.com/vcenteio/stockade/main/scripts/fork/install.sh
sh install-stockade.sh
```

It downloads the latest release (with the GitHub CLI if you are logged in to it, otherwise with `curl`), checks it against the release's `sha256sums.txt` and installs the `stockade` binary in `~/.local/bin`. If that directory is not on your `PATH`, the script says so. To install a specific release, pass its tag:

```sh
sh install-stockade.sh v0.9.5-stockade.1
```

Settings, through environment variables:

| Variable | Default | Effect |
| --- | --- | --- |
| `STOCKADE_INSTALL_DIR` | `~/.local/bin` | Where the binary goes. |
| `STOCKADE_SKILL_DIRS` | `~/.claude/skills`, plus `~/.agents/skills` if `~/.agents` exists | Where the agent skill goes (colon-separated). Set it empty to skip the skill. |
| `STOCKADE_REPO` | `vcenteio/stockade` | Repository to download releases from. |

Check the install with `stockade --version`. It prints something like `stockade 0.9.5-stockade.1`.

### Updating

From `v0.9.5-stockade.5` on, detach and run:

```sh
stockade update
```

It installs the latest release after checking its checksum, and updates the installed agent skills. Servers that are already running keep the old version until they restart. In a terminal, the command shows how many agents each one has and offers to stop it; the default is no, because stopping a server closes its panes. While the old server runs, stockade shows `restart to update`. On older releases, run the install script again.

`stockade skill update` updates only the skills. It looks in the same directories as the install script, skips those without a stockade skill, and keeps a replaced file as `SKILL.md.bak`.

### Agent skill

Releases after `v0.9.5-stockade.1` also carry an agent skill, which the script installs as `stockade/SKILL.md` in each skill directory. It teaches coding agents running inside a stockade pane to use the `stockade` command and the `STOCKADE_*` variables. The upstream `herdr` skill does not work here: it checks `HERDR_ENV` and drives the `herdr` binary, which talks to a different server. For agents without a skills directory, `stockade --skill` prints the same file.

### Project steps

A project can say how work on it goes in a `STEPS.md` file at its root. Every `## ` heading is a step, and the text below it tells the agent what to do there:

```markdown
## Plan
Write the plan and wait for approval.

## Code

## Tests
Run `just test`.
```

The agent panel then shows the step each agent is in, such as `3/3 Tests`, instead of the agent's name. The `stockade-steps` skill, installed next to the other one, tells agents to follow the file and report with `stockade steps`. A task can skip steps or get its own without changing the file. Projects without a `STEPS.md` are not affected.

Agents do not always load the skill by themselves, smaller models least of all. One line in their global instructions, such as `~/.claude/CLAUDE.md` for Claude Code, covers every project. To cover a single project, put it in its `CLAUDE.md` or `AGENTS.md`:

```markdown
When a project has a STEPS.md, follow its steps for every task and report them with the stockade-steps skill.
```

To keep Claude Code from asking about every report, allow `Bash(stockade steps:*)` in its settings.

Press `prefix+shift+s`, or right-click an agent and choose `Show steps`, to see all the steps with their instructions and the time spent in each. There you can also add steps to the current task or remove them, which leaves the files alone.

For steps of your own, write a `STEPS.local.md` next to `STEPS.md` and keep it out of git. Each step says where it goes, or comes last:

```markdown
## Benchmark
After: Code

Run `just bench` and compare with `main`.
```

`Before: Code` works too.

Progress is kept in `~/.local/state/stockade/stockade.db` (SQLite), so it survives restarts.

### Next to herdr

stockade and the official herdr can be installed together. The binary, configuration (`~/.config/stockade`), sockets and environment variables (`STOCKADE_*`) have their own names, so neither touches the other's sessions.

### Uninstall

```sh
rm ~/.local/bin/stockade
rm -rf ~/.claude/skills/stockade ~/.agents/skills/stockade ~/.claude/skills/stockade-steps ~/.agents/skills/stockade-steps
rm -f ~/.local/state/stockade/stockade.db
```

Remove `~/.config/stockade` as well if you want to delete the configuration and logs.

## How the fork is organised

| Branch | Purpose |
| --- | --- |
| `main` | Integration branch: upstream plus the rename and the fork's own changes. Never force-pushed. |
| `feat/*`, `fix/*` | One change each, branched from `main` and merged back into it. |
| `upstream-mirror` | The upstream `master` commit `main` was last synced with. Fast-forward only, never receives our commits. |

The rename is not kept as hand-made commits: `scripts/fork/apply-rename.sh` produces it, and `scripts/fork/gen-skill.sh` produces the agent skill. To bring in new upstream commits, run `scripts/fork/sync-upstream.sh`. It replays the fork on top of the new upstream (the generated parts are regenerated, so they never conflict), stops on real conflicts, and leaves the result as one commit on a local `sync/upstream-<sha>` branch to test before it reaches `main`.

The `upstream` remote is fetch-only. Bugs that also affect upstream are reported there as issues, never as pull requests.

## Contributing and security

Report bugs in this repository, not upstream, unless you can reproduce them with the official herdr. See [CONTRIBUTING](.github/CONTRIBUTING.md), and [SECURITY](.github/SECURITY.md) for vulnerabilities.

## Platforms

Linux only.

## License and attribution

Apache-2.0, same as upstream. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

The upstream documentation and the original README are at https://github.com/herdrdev/herdr. Much of what they describe still applies, apart from names and paths that this fork renames to avoid clashing with an installed herdr.
