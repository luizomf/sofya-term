#!/bin/bash
# The baseline, in one command: bench/run.sh [sofya] [sofya-tabs] [ghostty] [omxterm]
# sofya-tabs is the same in one of ten tabs, and the memory is of the eleven processes.
# The numbers go to bench/results.jsonl. Each terminal takes about three minutes with its
# window in front, of the same size whichever it is; leave the machine alone meanwhile.
# ONLY=film takes a minute and a half. What a film costs moves by a tenth from run to run, so
# compare in turns: ONLY=film bench/run.sh sofya ghostty ghostty sofya sofya ghostty
# Two programs of yours, both optional. FILM is a command that draws in full color, 30 frames a
# second, for over a minute. TERMBENCH is the path to termbench, whose insides scenes.py knows.
set -euo pipefail
[[ -z ${TMUX:-} ]] || { echo "not inside tmux: it would be measured too" >&2; exit 1; }
cd "$(dirname "$0")/.."
[[ $# -gt 0 ]] || set -- sofya
scratch=$PWD/.scratch
for name in "$@"; do
  case $name in
    sofya)
      app=$PWD/target/release/sofya
      command=("$app" --session bench --font-size 10.5 --pace "{pace}" -e "{run}")
      grid="48 145" ;;
    sofya-tabs)
      app=$PWD/target/release/sofya
      command=(python3 bench/tabs.py "$app" "{pace}" "{run}")
      grid="46 145" ;;
    ghostty)
      app=/Applications/Ghostty.app/Contents/MacOS/ghostty
      command=(open -n -a Ghostty --args --window-save-state=never --quit-after-last-window-closed=true
        --window-width=140 --window-height=47 --font-size=10.5 --background-opacity=1 --background-blur=false
        --window-position-x=40 --window-position-y=40 -e "{run}")
      grid="48 145" ;;
    omxterm)
      # A profile and a config of its own, with the font at 13.
      app=/Applications/OMXTerm.app/Contents/MacOS/OMXTerm
      command=(open -n --env "XDG_CONFIG_HOME=$scratch/config" -a OMXTerm --args
        "--user-data-dir=$scratch/omx-profile" -e "{run}")
      grid="47 142" ;;
    *) echo "unknown terminal $name" >&2; exit 1 ;;
  esac
  GRID=$grid caffeinate -du python3 bench/measure.py "$name" "$app" -- "${command[@]}"
  # Its window didn't live to see the end, and the next start of the Mac would run all this again.
  [[ $name != sofya ]] || rm -f "${XDG_RUNTIME_DIR:-$HOME/.local/state}/sofya-dev/bench.tab"
  sleep 5
done
