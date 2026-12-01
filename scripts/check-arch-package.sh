#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
  echo 'Usage: check-arch-package.sh WORKDIR' >&2
  exit 2
fi
workdir=$1
[[ $(uname -m) == x86_64 ]]
repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
package=$(cd "$repo_root" && cargo pkgid --locked --offline -p lyfy-cli)
version=${package##*#}
for page in "$repo_root/docs/man/lyfy.1" "$repo_root/docs/man/lyfy.conf.5"; do
  groff -Tascii -man -z -ww "$page"
done
mkdir -p "$workdir"
workdir=$(cd "$workdir" && pwd)
archive="$workdir/lyfy-v$version-source.tar.gz"
bash "$repo_root/scripts/archive-source.sh" "$version" "$archive"
extracted=$(mktemp -d "$workdir/lyfy-arch.XXXXXXXX")
trap 'rm -rf "$extracted"' EXIT
tar -xzf "$archive" -C "$extracted"
source_root="$extracted/lyfy-$version"
test -s "$source_root/LICENSE"
test -s "$source_root/NOTICE"
test -s "$source_root/DISTRIBUTION.md"
test -s "$source_root/THIRD_PARTY_LICENSES.txt"
test -s "$source_root/native-sources/VERSIONS"
(
  cd "$source_root"
  cargo build --frozen --release \
    --target x86_64-unknown-linux-gnu -p lyfy-cli --bin lyfy
  test "$(target/x86_64-unknown-linux-gnu/release/lyfy --version)" = "lyfy $version"
)
echo "Arch source archive checked: $archive"
