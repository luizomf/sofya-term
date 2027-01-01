#!/bin/sh
# Reports the way back to it as Pi does (OSC 7577), and writes down how it was started. Each line that it reads says
# what else to report: most of them are what an honest Pi never sends. By the name of another agent, it says hello in
# that one's words.
id=00000000-0000-7000-8000-$(printf %012d $$)
previous= option=
for word; do
  case $previous in --session | resume) id=$word ;; esac
  case $word in
    --resume=* | session_*) id=${word#*[=_]} ;;
    --no-daemon | --deny-tool=* | --add-dir=*) option=$word ;;
  esac
  previous=$word
done
text() { printf %s "$1" | base64 | tr -d '\n'; }
# report PID TIME TOKEN ARGUMENT…: with no arguments, that it's over
report() {
  body=pid=$1:time=$2 token=$3
  shift 3
  if [ $# = 0 ]; then
    body=$body:clear=1
  else
    list=
    for word; do list=$list,$(text "$word"); done
    body=$body:argv=${list#,}:cwd=$(text "${FOLDER:-$(pwd -P)}")
  fi
  mac=$(printf %s "$body:$token" | { sha256sum 2> /dev/null || shasum -a 256; } | cut -c 1-64)
  printf '\033]7577;%s:mac=%s\033\\' "$body" "$mac"
}
now() { date +%s; }
# Started by another agent, which gave it the token as it does to whatever it runs: this speaks in the name of that one.
if [ -n "${SPEAKS_FOR-}" ]; then
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    report "$SPEAKS_FOR" "$(now)" "$OSC7577_TOKEN" pi --session ffffffff-0000-7000-8000-000000000000
    sleep 0.05
  done
  exit 0
fi
trap 'exit 0' TERM HUP # as Pi ends then: well, and with no word of it
echo "$*" >> "$HOME/started"
echo "${#OSC7577_TOKEN}" > "$HOME/token"
other=ffffffff-0000-7000-8000-000000000000
echo "${0##*/} is here"
while read -r line; do
  case $line in
    quit)
      report $$ "$(now)" "$OSC7577_TOKEN"
      exit 0
      ;;
    crash) exit 0 ;;
    forged) report $$ "$(now)" "${OSC7577_TOKEN}x" pi --session $other ;;
    forged-end) report $$ "$(now)" "${OSC7577_TOKEN}x" ;;
    late) report $$ $(($(now) - 61)) "$OSC7577_TOKEN" pi --session $other ;;
    before) report $$ $(($(now) - 30)) "$OSC7577_TOKEN" pi --session $other ;;
    foreign-ahead) report $PPID $(($(now) + 50)) "$OSC7577_TOKEN" ;;
    foreign) report $PPID "$(now)" "$OSC7577_TOKEN" pi --session $other ;;
    foreign-end) report $PPID "$(now)" "$OSC7577_TOKEN" ;;
    guess)
      # Whoever got the token far from here cannot see who is in front, and tries every number.
      tried=$(($$ - 40))
      while [ "$tried" -le $$ ]; do
        report "$tried" "$(now)" "$OSC7577_TOKEN" pi --session $other
        tried=$((tried + 1))
      done
      ;;
    skills) report $$ "$(now)" "$OSC7577_TOKEN" pi --session "$id" -ns --skill "$HOME/.pi/agent/skills" ;;
    other-skills) report $$ "$(now)" "$OSC7577_TOKEN" pi --session "$id" -ns --skill "$HOME/skills" ;;
    unknown) report $$ "$(now)" "$OSC7577_TOKEN" pi --session "$id" --extension ./x.ts ;;
    another) report $$ "$(now)" "$OSC7577_TOKEN" /bin/sh -c "echo $id" ;;
    elsewhere) FOLDER=/ report $$ "$(now)" "$OSC7577_TOKEN" pi --session "$id" ;;
    *)
      case ${0##*/} in
        copilot) set -- copilot --resume="$id" ${option:+"$option"} ;;
        kimi) set -- kimi -r "session_$id" ;;
        crush) set -- "$0" --session "$id" ;;
        codex) set -- "$0" ${option:+"$option"} resume "$id" ;;
        *) set -- pi --session "$id" -t read,grep --no-extensions ;;
      esac
      report $$ "$(now)" "$OSC7577_TOKEN" "$@"
      ;;
  esac
  echo "answer to $line"
done
