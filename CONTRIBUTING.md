# Contributing to lyfy

Read [ARCHITECTURE.md](ARCHITECTURE.md) first. Its boundaries are mandatory.

## Branch policy

- `main` is the default branch and is protected without bypass actors.
- All changes reach main through pull requests.
- Merge mode is rebase only. Merge commits, squash merge and force pushes to
  main are disabled. Resolve conflicts on the topic branch before merging.
- All required checks must pass before merging. CI validates every commit in
  the PR, architecture, formatting, clippy, tests, build and the Arch source
  archive.

## Small Conventional Commits

Each commit must have one purpose and this subject format:

```text
<type>[(scope)][!]: <description>
```

Allowed types: feat, fix, refactor, docs, test, chore, perf, build, ci, style,
revert. Subjects have at most 72 characters.

No special exceptions for merge, fixup, squash, amend or release messages.
Undo changes with a new conventional `revert:` commit. Do not leave temporary
history-cleanup commits in a PR.

Each commit changes at most 300 lines and 12 files. Cargo.lock is generated and
excluded from these size limits. Renames count the actual edited lines. Binary
assets are not accepted in development commits. These are maximum limits, not
targets; keep related work smaller when possible.

Enable local checks once per clone:

```sh
git config core.hooksPath .githooks
```

Hooks validate the subject and staged size and reject direct pushes to main.
CI checks all PR commits, so local hooks are a convenience, not the protection
boundary. The GitHub ruleset in `.github/rules/main.json` records the intended
server configuration.

## Development loop

```sh
python3 scripts/check-architecture.py
python3 scripts/test-architecture.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build -p lyfy-cli --locked --release
cargo test -p lyfy --locked
bash scripts/check-library-deps.sh
bash scripts/check-commits.sh --range origin/main..HEAD
```

Tests use temporary target roots and synthetic data. Never run fmt/apply with
`--write` against a developer's real system as a test. Core changes must remain
usable through the library API without CLI/environment configuration.
Keep API/rule tests in crates/lyfy/tests and executable integration tests in
crates/lyfy-cli/tests. Cargo commands use -p lyfy for the library, -p lyfy-cli
for the executable, and --workspace for shared checks.

## Versioning

Follow [Semantic Versioning 2.0.0](https://semver.org/) strictly. Use the
`0.MINOR.PATCH` series during initial development. Release from an existing
main commit whose Cargo workspace version matches the version in the Git tag.
Wait for the first release version to be selected before creating tags. See
[RELEASING.md](RELEASING.md) for the release and archive checks.
