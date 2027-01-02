#!/bin/bash
# Fails when two tests of one crate keep their files in a folder of the same name. Many tell theirs apart by the number
# of the process alone, and the tests of a crate are threads of one process: whichever ends first removes the folder of
# the other.
set -euo pipefail
cd "$(dirname "$0")/.."
found=$(
  git ls-files -co --exclude-standard '*.rs' | while IFS= read -r source; do
    [[ -e $source ]] || continue # deleted, and not committed yet
    grep -HnoE 'format!\("[^"{]+\{\}", (std::)?process::id\(\)' "$source" || true
  done | awk '{
    where = $0; sub(/:format!.*/, "", where)
    name = $0; sub(/.*format!\("/, "", name); sub(/".*/, "", name)
    crate = where; sub(/\/.*/, "", crate)
    key = crate " " name
    if (!(key in first)) { first[key] = where; next }
    if (first[key] != "") { print first[key] ": " name; first[key] = "" }
    print where ": " name
  }'
)
[[ -z $found ]] || { echo "$found"; echo "two tests of one crate name the same folder: give each a name of its own"; exit 1; }
