#!/bin/zsh -f
# Runs inside the terminal under test: says which phase it is in, so that
# measure.py, outside, knows what it is sampling. Usage: workload.zsh RUN_DIR FILE
# FILM and TERMBENCH, in RUN_DIR/tools, are paths to programs, or empty to skip them.
zmodload zsh/datetime
run=$1 file=$2
source "$run/tools"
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
phase full-scrollback
sleep 10
if [[ -n $FILM ]]; then
  phase film
  # In the foreground: zsh gives a background job /dev/null for a keyboard.
  (sleep 60; pkill -P $$ -x "${FILM:t}") &
  "$FILM" --from 4 # the part that moves most
fi
if [[ -n $TERMBENCH ]]; then
  phase scenes
  python3 "${0:h}/scenes.py" "$TERMBENCH" "$run/scenes" --seconds 2
fi
phase done
sleep 3 # for the last sample
