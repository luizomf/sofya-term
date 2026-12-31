#!/bin/bash
# Fails when the code names an agent outside of `panes/src/agents`, where each has a file. The rest asks for what is
# in there, so that the next agent is one more file. Comments and tests may name any.
set -euo pipefail
cd "$(dirname "$0")/.."
found=$(
  git ls-files -co --exclude-standard '*/src/*.rs' ':!panes/src/agents.rs' ':!panes/src/agents/*' | while IFS= read -r source; do
    [[ -e $source ]] || continue # deleted, and not committed yet
    for file in panes/src/agents/*.rs; do
      awk -v name="$(basename "$file" .rs)" -v file="$source" '
        BEGIN {
          first = substr(name, 1, 1)
          capitals = name == "pi" ? "" : "|" toupper(name) # `PI` is a number
          name = "([" first toupper(first) "]" substr(name, 2) capitals ")"
        }
        /^#\[cfg\(test\)\]$/ { may_end = 1; next }
        may_end && /^mod tests/ { exit }
        { may_end = 0; line = $0; sub(/(^|[[:space:]])\/\/.*/, "", line) }
        line ~ "(^|[^a-z])" name "([^a-z]|$)" { print file ":" FNR ": " $0 }
      ' "$source"
    done
  done
)
[[ -z $found ]] || { echo "$found"; echo "what is of one agent goes in its file in panes/src/agents"; exit 1; }
