#!/usr/bin/env bash
# Puts the files of a release and those of the version before into two folders, for the check of the release
# files (.github/workflows/release-files.yml).
#
#   VERSION=X.Y.Z CALLED=true|false scripts/release-files-get.sh DIR PATTERN...
#
# CALLED=true: DIR/new already holds the files of this run. Else they are downloaded from the published release
# vX.Y.Z. DIR/old gets the files of the newest published release below X.Y.Z. In both folders only what fits a
# PATTERN is kept, and every file must have the checksum of its SHA256SUMS.txt.
set -euo pipefail

dir="${1:?DIR}"
shift
[ "$#" -gt 0 ] || { echo "no pattern" >&2; exit 2; }
fail() { echo "::error::$*" >&2; exit 1; }
[[ "${VERSION:?}" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || fail "not a version: $VERSION"
mkdir -p "$dir/new" "$dir/old"

if [ "${CALLED:?}" != true ]; then gh release download "v$VERSION" --dir "$dir/new"; fi
# The released versions with this one among them, in order: the line before this one is the version before.
tags="$(gh release list --exclude-drafts --exclude-pre-releases --limit 200 --json tagName --jq '.[].tagName')"
before="$(printf '%s\nv%s\n' "$tags" "$VERSION" | sort -Vu | awk -v v="v$VERSION" '$0 == v { print last; exit } { last = $0 }')"
[ -n "$before" ] || fail "no published release before $VERSION"
gh release download "$before" --dir "$dir/old"

for folder in new old; do
  (
    cd "$dir/$folder"
    if command -v sha256sum >/dev/null; then sha256sum --check --strict SHA256SUMS.txt; else shasum -a 256 --check --strict SHA256SUMS.txt; fi
    for file in *; do
      keep=no
      for pattern in "$@"; do
        # shellcheck disable=SC2254 # the pattern is meant as one
        case "$file" in $pattern) keep=yes ;; esac
      done
      [ "$keep" = yes ] || rm -f -- "$file"
    done
    echo "$folder: $(printf '%s ' *)"
  )
done
