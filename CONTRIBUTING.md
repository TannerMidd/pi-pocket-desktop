# Contributing

Pi Pocket Desktop is an alpha maintained by one person.

- Issues: bug reports, crashes, and gaps compared with the Pi Pocket web app. Use the bug report form.
- Pull requests: a small fix can go straight to a pull request. For a larger change or a new feature, open an issue first.
- Questions about the server or the web app belong in [Pi Pocket](https://github.com/TannerMidd/pi-pocket).

## Build and test

Prerequisites are in [docs/building.md](docs/building.md). CI runs:

```sh
cargo check --locked -p pp-desktop --bin pi-pocket-desktop
cargo clippy --locked -p pp-protocol -p pp-state -p pp-desktop --features pp-desktop/dev-tooling --no-deps --all-targets -- -D warnings
cargo test --locked --workspace --features pp-desktop/dev-tooling
```

If you change a script or a workflow, also run:

```sh
./scripts/check-workflows.sh
for f in scripts/*.sh; do bash -n "$f"; done
shellcheck scripts/*.sh
```

## Rules the repository follows

- Clippy runs with `-D warnings`: a pull request must add no warning.
- A fix should come with a test that fails without it, where a test is possible.
- The `dev-tooling` feature (Rune's inspect socket) is for tests and development only. Release builds must not enable it; CI checks this.
- Workflow actions are pinned to a full commit SHA, and workflows have no top-level write permission (`scripts/check-workflows.sh`).
- The pinned Pi Pocket server version is the same in `crates/pp-protocol/src/compat.rs`, `scripts/bundle.sh`, and `scripts/install.sh`; a unit test checks it.
- Do not put real tokens, personal paths, or private session data in code, tests, or screenshots.

There is no CLA or DCO. By contributing, you agree that your contribution is licensed under the [MIT License](LICENSE).
