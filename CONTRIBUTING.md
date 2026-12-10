# Contributing to PNeX Flow

Read [`CLAUDE.md`](CLAUDE.md) before your first change. It has the rules, the commands and the CI gates. It is for humans and for AI agents.

## Report a problem

Open an issue on [Pnex/pnex-flow](https://github.com/Pnex/pnex-flow/issues). Give the version, the `flows.json` that shows the problem, what you expected and what happened.

## Send a change

1. Clone with the submodules: `git clone --recursive git@github.com:Pnex/pnex-flow.git`.
2. Make a branch from `main`.
3. Make the change. A new node needs its ported Node-RED spec tests (`CLAUDE.md` rule 1).
4. Run `cargo fmt`, `cargo clippy --all-features --tests --all`, `cargo test --workspace --features full` and `uv run pytest ./tests -v` (or `task check`).
5. If the change changes a behaviour in `docs/`, update the doc in the same commit.
6. Open a pull request against `main`.

We do not send changes to EdgeLinkd upstream (`docs/architecture/overview.md` D2).

## Conduct

See [`.github/CODE_OF_CONDUCT.md`](.github/CODE_OF_CONDUCT.md).
