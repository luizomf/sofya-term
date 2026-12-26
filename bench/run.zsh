#!/bin/zsh -f
# The baseline, in one command: bench/run.zsh [toyterm] [ghostty] [omxterm]
# The numbers go to bench/results.jsonl. Each terminal takes about three minutes with its
# window in front, of the same size whichever it is; leave the machine alone meanwhile.
# FILM is a program that draws in full color at 30 frames a second, TERMBENCH is termbench.
[[ -n $TMUX ]] && { print -u2 "not inside tmux: it would be measured too"; exit 1 }
cd "${0:A:h}/.."
root=$PWD scratch=$PWD/.scratch
for name in ${@:-toyterm}; do
  case $name in
    toyterm)
      app=$root/target/release/toyterm
      command=($app --session bench --font-size 10.5 --pace "{pace}" -e "{run}") grid="48 145" ;;
    ghostty)
      app=/Applications/Ghostty.app/Contents/MacOS/ghostty
      command=(open -n -a Ghostty --args --window-save-state=never --quit-after-last-window-closed=true
        --window-width=138 --window-height=46 --font-size=10.5
        --window-position-x=40 --window-position-y=40 -e "{run}") grid="47 143" ;;
    omxterm)
      # A profile and a config of its own, with the font at 13.
      app=/Applications/OMXTerm.app/Contents/MacOS/OMXTerm
      command=(open -n --env XDG_CONFIG_HOME=$scratch/config -a OMXTerm --args
        --user-data-dir=$scratch/omx-profile -e "{run}") grid="47 142" ;;
    *) print -u2 "unknown terminal $name"; exit 1 ;;
  esac
  GRID=$grid caffeinate -du python3 bench/measure.py $name $app -- $command || exit
  sleep 5
done
