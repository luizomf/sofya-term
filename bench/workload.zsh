#!/bin/zsh -f
# Runs inside the terminal under test: says which phase it is in, so that
# measure.py, outside, knows what it is sampling. Usage: workload.zsh RUN_DIR FILE FILM
zmodload zsh/datetime
run=$1 file=$2 film=$3
phase() { print -r -- "$EPOCHREALTIME $1" >>"$run/phases" }

print $$ >"$run/shell"
sleep 2
stty size >"$run/size"
printf '\e[2 q' # a cursor that stays still
sleep 8          # let the window settle
phase still
sleep 15
printf '\e[1 q' # and one that blinks
sleep 2
phase blinking
sleep 15
printf '\e[2 q'
phase file
repeat 10 cat -- "$file"
phase after-file
sleep 10
if [[ -x $film ]]; then
  phase film
  # In the foreground: zsh gives a background job /dev/null for a keyboard.
  (sleep 60; pkill -P $$ -x "${film:t}") &
  "$film" --from 4 # the part that moves most
fi
phase done
sleep 600 # measure.py closes the terminal
