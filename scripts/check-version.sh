#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C
number='(0|[1-9][0-9]*)'
identifier="($number|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
build='[0-9A-Za-z-]+'
version="^$number\.$number\.$number(-$identifier(\.$identifier)*)?(\+$build(\.$build)*)?$"
if [[ $# != 1 || ! "$1" =~ $version ]]; then
  echo 'Expected a valid SemVer 2.0.0 version.' >&2
  exit 2
fi
