#!/bin/zsh -f
# What tells a good drawing from a bad one, to look at in two terminals side by side.
b=$'\e[1m' i=$'\e[3m' n=$'\e[0m' dim=$'\e[2m'
sample='The quick brown fox: 0O 1lI| @#&%$ {[(<=>)]} ~^ gjpqy'
print -r -- "$sample"
print -r -- "$b$sample$n"
print -r -- "$i$sample$n"
print -r -- "$b$i$sample$n"
print -r -- "áàâãéêíóôõúüç ÁÀÂÃÉÊÍÓÔÕÚÜÇ ñ ß € £ « » “ ” — … · ×"
icons=$'\uf09b \uf07c \uf17c \ue7a8 \uf489 \uf121 \uf015 \uf0e7 \uf1d3 \ue718 \U000f0954 \U000f0a7a'
print -r -- "$icons  ${icons// /}|"
print -r -- "$b$icons  ${icons// /}|$n"
print -r -- $'\e[34m\uf07c \e[0msrc  \e[33m\ue7a8 \e[0mmain.rs  \e[35m\uf418 \e[0mmain  \e[32m\uf00c \e[0mdone  \e[1;34m\uf07c \e[0;1msrc \e[33m\ue7a8 \e[0;1mmain.rs\e[0m'
print -r -- $'\e[32m\u23fa\e[0mBash(ls)  \u23fa text \u23f8 paused \u23f9stop \u23f5\u23f5 auto'
print -r -- $'\u26a0 careful \u2714 done \u2718 not \u2139 info \u25cf \u25cb \u25d0 \u25b6 \u25b8 \u2610 \u2611 \u2192 \u21bb'
print -r -- $'\u2722 \u2733 \u2736 \u273b \u273d \u00b7 Thinking\u2026   \u23bf  Read 3 files   \u276f prompt'
print -r -- $'emoji \U1f44b \U1f680 \u2705 \u274c \U1f468\u200d\U1f469\u200d\U1f467 \U1f1e7\U1f1f7 \u2764\ufe0f|   \u65e5\u672c\u8a9e \ud55c\uad6d\uc5b4|'
print -r -- '❤️☀️🎈🎈🪊🥁🐶🍎🚗🌙🚗👩‍🚀📷🔵👩‍🚀🚗⚙️🚗🎉🏠🌱🌎|'
print -r -- $'\e[4msingle\e[0m \e[4:2mdouble\e[0m \e[4:3;58:2::255:128:170mcurly\e[0m \e[4:4mdotted\e[0m \e[4:5mdashed\e[0m \e[9mstruck\e[0m \e[2mfaint\e[0m \e[7minverse\e[0m'
print -r -- $'\e[44;30m \uf015 ~/src \e[45;34m\ue0b0\e[30m \ue0a0 main \e[0;35m\ue0b0\e[0m  \ue0b6\e[7mround\e[0m\ue0b4  \ue0b1 \ue0b3 \ue0b5 \ue0b7 \ue0bc\ue0ba'
print -r -- '╭──────┬──────╮ ┌─┬─┐ ╔═╦═╗ ┏━┳━┓ ┄┄┅┅┈┈ ╱╲╳ ░▒▓█ ⣿⣷⣄⡀'
print -r -- '│ round│corner│ ├─┼─┤ ╠═╬═╣ ┣━╋━┫ ┆┇┊┋╎╏ ▖▗▘▝▞▚ ◢◣◤◥'
print -r -- '╰──────┴──────╯ └─┴─┘ ╚═╩═╝ ┗━┻━┛ ╴╵╶╷╸╹╺╻'
print -r -- '▁▂▃▄▅▆▇█ ▏▎▍▌▋▊▉█ ╒╤╕╓╥╖ ╞╪╡╟╫╢ ╘╧╛╙╨╜'
