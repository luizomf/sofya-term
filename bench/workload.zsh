#!/bin/zsh -f
# Runs inside the terminal under test: says which phase it is in, so that
# measure.py, outside, knows what it is sampling. Usage: workload.zsh RUN_DIR FILE FILM
zmodload zsh/datetime
run=$1 file=$2 film=$3
phase() { print -r -- "$EPOCHREALTIME $1" >>"$run/phases" }

print $$ >"$run/shell"
sleep 6 # let the window open and settle
stty size >"$run/size"
phase idle
sleep 20
phase file
repeat 10 cat -- "$file"
phase after-file
sleep 10
if [[ -x $film ]]; then
  phase film
  # In the foreground: zsh gives a background job /dev/null for a keyboard.
  (sleep 60; pkill -P $$ -x "${film:t}") &
  "$film"
fi
phase done
sleep 600 # measure.py closes the terminal
