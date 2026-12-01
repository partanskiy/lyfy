#!/usr/bin/env bash
set -euo pipefail
repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
for version in 0.0.0 0.13.42 1.0.0 10.200.300 1.0.0-rc.1 1.0.0-01a 1.0.0+001 1.0.0-alpha.0+build.1; do
  bash "$repo_root/scripts/check-version.sh" "$version"
done
for version in 00.1.0 0.01.0 0.1.01 0.1.-1 0.1 0.1.0.0 v0.1.0 0.1.0- 0.1.0-01 0.1.0-rc.01 0.1.0+ 0.1.0+.build 0.1.0+build..1 0.1.0-β $'0.1.0\n' ''; do
  if bash "$repo_root/scripts/check-version.sh" "$version" 2>/dev/null; then
    echo "Accepted invalid release version: $version" >&2
    exit 1
  fi
done
echo 'Release version validation passed.'
