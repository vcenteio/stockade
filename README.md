# stockade

> **Unofficial fork of [herdr](https://github.com/herdrdev/herdr).** Not affiliated with or supported by the herdr authors. Use the official project if you want the supported build.

stockade is a terminal workspace manager for coding agents (a Rust TUI with a server-owned runtime), forked so we can carry changes the upstream project does not accept from third parties: TUI behaviour, runtime internals, agent integrations and team-specific workflow.

Status: foundation work in progress. Binary naming, install instructions and releases are not final yet.

## How the fork is organised

| Branch | Purpose |
| --- | --- |
| `upstream-mirror` | Fast-forward only copy of `herdrdev/herdr` `master`. Never receives our commits. |
| `feat/*`, `fix/*` | One change each, branched from the mirror and rebased on it. |
| `main` | Integration branch. Never force-pushed. |

The `upstream` remote is fetch-only. Bugs that also affect upstream are reported there as issues, never as pull requests.

## Platforms

Linux only.

## License and attribution

Apache-2.0, same as upstream. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

The upstream documentation and the original README are at https://github.com/herdrdev/herdr. Much of what they describe still applies, apart from names and paths that this fork renames to avoid clashing with an installed herdr.
