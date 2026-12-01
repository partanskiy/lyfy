# Releases

GitHub is the release archive host for Arch Linux x86_64 (amd64). Main
protection and required checks apply to every PR. Release tags are created
after a release version has been selected.

## Version policy

lyfy follows [SemVer 2.0.0](https://semver.org/). Its public interfaces include
the CLI commands, configuration and machine-readable reports, and the Rust API
exported at the library crate root. Major version zero denotes initial
development, when these interfaces may still change.

Use `MAJOR.MINOR.PATCH` with no leading zeroes, and follow SemVer syntax for
pre-release identifiers and build metadata. During initial development,
increment PATCH for compatible fixes. Increment MINOR and reset PATCH to zero
for features or incompatible changes while MAJOR is zero. Release notes
describe compatibility changes. Version `1.0.0` will establish a stable public
API.

Cargo uses its implicit development version until the first release version is
selected. Set a shared workspace version and update the lockfile in a regular
PR when preparing the first release. Cargo versions feed the executable and
its reports. Published versions are immutable.

## Tag an existing main commit

For a release, select a main commit with the desired workspace version and
create an annotated Git tag with that version prefixed by `v`.

GitHub Actions verifies the tag, workspace version, main ancestry and target
architecture. It reruns architecture, formatting, clippy, CLI and library
checks and builds against Arch Linux libalpm and libarchive.

The release contains the binary with documentation, man pages and notices,
the corresponding source archive and SHA256SUMS. The source archive includes
vendored Rust dependencies, offline Cargo configuration, dependency notices,
and the matching upstream pacman/libalpm sources and Arch packaging materials.
See [DISTRIBUTION.md](DISTRIBUTION.md) for license obligations.

## Check the source archive locally

On Arch Linux x86_64, use the pacman-managed Rust toolchain, Python, Git, groff,
pkgconf, libarchive and licenses.

```sh
bash scripts/check-arch-package.sh /tmp/lyfy-package-check
```

The required PR check validates the man pages, creates and unpacks the source
archive from the selected commit, verifies the license notices and builds it
offline with `cargo build --frozen`. It verifies the executable's version in the
temporary build directory.
