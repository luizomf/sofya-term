#!/bin/bash
# Fails when a message that was in a release has other bytes now: somebody's open shells speak it. Only those of a release whose
# newest version is older than all that this build speaks are free: docs/releasing.md says what that takes.
set -euo pipefail
cd "$(dirname "$0")/.."
oldest=$(sed -n 's/^pub const VERSIONS: .* = \([0-9]*\)\.\.=[0-9]*;$/\1/p' wire/src/lib.rs)
[[ -n $oldest ]] || { echo "messages.sh: which versions does wire/src/lib.rs speak?" >&2; exit 1; }
for tag in $(git tag --merged HEAD --list nightly 'v*'); do
  newest=$(git ls-tree --name-only "$tag" wire/tests/ | sed -n 's/.*version\([0-9]*\)\.bin$/\1/p' | sort -n | tail -n 1)
  [[ $newest -ge $oldest ]] || continue
  git diff --exit-code --no-renames --diff-filter=a --stat "$tag" -- 'wire/tests/version*.bin' || {
    echo "$tag was installed with these messages as they were: put them back, and the new ones in a new version"
    exit 1
  }
done
