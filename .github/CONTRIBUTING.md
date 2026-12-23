# Contributing to stockade

stockade is a small, unofficial fork of [herdr](https://github.com/herdrdev/herdr), maintained in spare time. Replies can take a while.

## Bugs

Open an issue with the bug report form. Include the output of `stockade --version` and the shortest steps that show the problem.

If you can reproduce the bug with the official herdr, it comes from upstream. Report it there, following [their contributing guide](https://github.com/herdrdev/herdr/blob/master/CONTRIBUTING.md). Please do not send stockade problems to the herdr authors: they do not support this fork.

## Pull requests

Open an issue first and wait for a reply before writing code, so you do not spend time on something that will not be merged. Changes that upstream would accept belong upstream.

If you go ahead:

- Branch from `main` and keep the pull request to one change.
- Use lowercase [conventional commits](https://www.conventionalcommits.org/), such as `fix: handle pane focus`.
- Add a test for behaviour changes, and run `just lint` and `just ci-tests`.
- Read the first section of [AGENTS.md](../AGENTS.md). It explains where fork changes live and which files are generated.

Using a coding agent is fine. You are responsible for what it writes, and you should have run the result yourself.

Contributions are made under the [Apache-2.0 license](../LICENSE).
