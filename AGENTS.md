# Project instructions

- Read ARCHITECTURE.md first and enforce its layer boundaries.
- Keep exactly two workspace packages: lyfy (library) and lyfy-cli (binary lyfy).
- Only lyfy-cli depends on lyfy. Inputs own launch defaults, CLI, ENV and TOML loading; lyfy owns typed settings and validation.
- Keep exactly four independent application operations: lint, fmt, save, apply.
- Application operations must never import or invoke one another; share named services.
- lib.rs is an explicit public facade; api.rs alone dispatches to application. Internal layer modules stay private.
- Do not add an outputs layer or a fifth command without an architecture discussion.
- Target Arch Linux only. Never mutate the developer's host during tests.
- Keep main protected; use topic branches and pull requests, rebase merge only.
- Use small Conventional Commits. No merge, fixup, squash, amend or release-only exceptions.
- A commit changes at most 300 lines and 12 files, excluding generated Cargo.lock.
- Releases tag existing main commits. Never require a dedicated release commit.
- Use strict SemVer 2.0.0. Keep releases and tags pending until the owner selects the first version.
- Every PR must pass all required CI jobs. The owner authorizes rebase merges of green PRs.
- Release Arch Linux x86_64 (amd64) archives on GitHub. Include dependency notices and static man pages.
- Own source license: Apache-2.0. Combined builds with the alpm bindings and libalpm follow GPL-3.0-only. Ship corresponding dependency sources and notices with releases.
- All configuration fields need a snake_case flag and LYFY_UPPER_CASE environment variable.
- Preserve flag > environment > TOML > default precedence.
- Store concrete files and host overlays. Do not introduce configuration templates.
- Keep secrets out of fixtures, output, Git and documentation.
- Use ASCII punctuation in prose and comments.
- Run architecture checks, rustfmt, clippy, library and CLI tests, release build and commit validation before opening a PR.

- Public examples, fixtures, documentation and release metadata must use synthetic environments. Keep real users' account names, hosts, file inventories and deployment plans outside this repository unless explicitly authorized for publication. Existing public availability elsewhere is not publication authorization.
