# Contributing to SpiderCleaner

Thank you for wanting to help. You do not have to write code for that: a clear bug report, or a word that confused you,
is just as useful.

> **Status:** the app is released (0.2.x) for macOS, Linux and Windows. A development build runs the whole flow
> on sample data: made-up applications in a test folder. Only a release build uses the parts that ask a real
> system. What was tested where is in [docs/features.md](docs/features.md): the macOS part has fewer automatic tests
> than the other two, and one test by hand on a Mac in daily use.
> Please never run a release build that you built yourself, or its real tests, on a computer you use:
> [Building and testing](docs/development.md#tests-on-a-real-system).

| You want to | Do this |
| --- | --- |
| report a bug | [Open a bug report](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues/new?template=bug_report.yml) |
| suggest something | [Open a suggestion](https://github.com/Fahed-Alhammadi/SpiderCleaner/issues/new?template=feature_request.yml) |
| report a security problem | [Report it privately](https://github.com/Fahed-Alhammadi/SpiderCleaner/security/advisories/new), never in an issue |
| fix a text or a guide | Send a pull request right away |
| change how SpiderCleaner works | Open an issue first, so that we agree on the way before you spend an evening on it |

## Set up

You need Node.js 26 with npm, Rust through [rustup](https://rustup.rs) (the version is named in `rust-toolchain.toml`),
and what Tauri needs on your system. [Building and testing](docs/development.md#what-you-need) lists it for macOS,
Windows and Linux.

```bash
git clone https://github.com/Fahed-Alhammadi/SpiderCleaner.git
cd SpiderCleaner/desktop
npm ci
npm run tauri:dev
```

This starts a development build with its own identifier and data folder. It cannot act on the apps or folders of your
computer. It works on made-up applications in a test folder below its own data folder, and a banner says so.

## Check your change

The same commands CI runs for your pull request (`.github/workflows/ci.yml`). A pull request that changes
only texts or pictures skips the builds there and runs the tests of the interface, the lint and the audit.
One that changes only `Website/` runs the website's own workflow (`pages.yml`) instead:

```bash
cd desktop
npm run typecheck
npm test
npm run build
cd ..
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

On GitHub the adapters are also tested against a real system, with dummy applications on machines that are
thrown away afterwards. You do not run those tests yourself. If a macOS job of your pull request is
cancelled after 15 minutes in the queue, GitHub had no free macOS runner. That is not a fault of your
change: a maintainer starts the job again.

## What a good pull request looks like

- **One thing at a time.** Two small pull requests are easier than one big one.
- **A test that fails without your change.** For anything that decides what may be moved, also a test for the
  neighbour that must stay: the folder with the similar name, the shared folder, the link.
- **Say how you tried it**, not only that the tests pass. Never try it on your own apps: use test data.
- **A line in [CHANGELOG.md](CHANGELOG.md)** under "Unreleased" when users notice the change.
- **The check `CI passed` is green.** It sums up everything that was tested for your change, and a pull request is
  merged only with it. Nobody pushes to `main` directly, the owner included.
- **No secrets**, real paths, real app lists or names of real people in code, tests or pictures.
- **New dependencies:** use the newest stable version, and say why the project needs it. After a change of a
  crate the app links or of a runtime npm package, write the third-party notices again and commit them, or CI
  fails: `cargo fetch --locked`, `npm ci` in `desktop/`, then `node scripts/third-party-notices.mjs`. For a pull
  request of Dependabot the steps are in [Releasing](docs/releasing.md#a-pull-request-of-dependabot).

## How SpiderCleaner is made

- **One app for three systems.** A Tauri 2 app with a Rust core and a React interface.
- **The rules live in the core.** `crates/core` decides what may be moved. It has no interface and does not depend on
  Tauri, so every rule can be tested alone.
- **Evidence, not scores.** An entry is offered only with proof of who owns it. One point against blocks it.
  [How SpiderCleaner decides](docs/safety.md) is the reference, and code must not be more generous than that page.
- **Move, never delete.** Leftovers go to a recovery folder. There is no fallback that deletes.
- **A debug build cannot act on the real system.** This is decided at compile time. Please do not add a way around it.
- **The interface is the less trusted side.** It asks for named actions and never passes paths or commands.

## Where things are

| Path | What is in it |
| --- | --- |
| `crates/core` | `spidercleaner-core`: identifiers, the kinds of leftovers, the safety gate for builds |
| `crates/fsops`, `recovery`, `storage`, `platform`, `engine` | The engine: file operations below one opened folder, the recovery folder, the index, the seam to a system with a made-up system for tests, and the flows |
| `crates/adapter-macos`, `adapter-linux`, `adapter-windows` | One adapter per real system: the rules as plain code that is tested everywhere, and a small binding to the system that only a release build contains |
| `crates/winsys` | The one crate that calls Windows directly, and the only one with `unsafe` code |
| `desktop/src` | The interface (React, TypeScript, Vite) |
| `desktop/src-tauri` | The Tauri crate: window, commands, bundle settings |
| `Website/` | The website, published with GitHub Pages |
| `docs/` | The guides, and the README pictures in `docs/assets/` |
| `scripts/` | Helper scripts, such as the one that draws the README header |
| `.github/` | CI, Dependabot, issue forms, pull request template |

[Building and testing](docs/development.md) has more detail.

## License

What you contribute is released under the [MIT License](LICENSE), like the rest of SpiderCleaner.
