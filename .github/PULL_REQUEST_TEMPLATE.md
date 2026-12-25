## What changes, and why

<!-- A few sentences. Link the issue if there is one: "Fixes #123". -->

## How you tried it

<!-- What did you do to see it work? Development builds only see test data. Say which test data you used. -->

## Before you send it

- [ ] `cargo test --workspace` and, in `desktop/`, `npm test` pass
- [ ] There is a test that fails without this change, or it is only a text
- [ ] Nothing in a debug build can reach real apps or real user folders
- [ ] `CHANGELOG.md` has a line under "Unreleased", if users notice the change
- [ ] If a crate the app links or a package of the interface changed: `node scripts/third-party-notices.mjs` ran, and its file is part of this change
- [ ] No passwords, tokens, real paths or real app lists in code, tests or pictures
