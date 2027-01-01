#!/bin/sh
# Keeps the files of Grok Build that Sofya reads, and writes down how it was started. It may have several conversations
# open, as the real one.
state=$HOME/.grok
count=0 number=0
id() { printf '00000000-0000-7000-a000-%011d%d' $$ "$1"; }
# In a second there may be several.
now() {
  count=$((count + 1))
  at=$(date -u +%Y-%m-%dT%H:%M:%S).$(printf %03d $count)123456Z
}
# spoken MESSAGES: what it writes of what was said in this one
spoken() {
  mkdir -p "$state/sessions/here/$id"
  printf '{"num_messages":%d,"last_active_at":"%s"}' "$1" "$at" > "$state/sessions/here/$id/summary.json"
}
opens() {
  now
  rows=$rows${rows:+,}$(printf '{"session_id":"%s","pid":%d,"pid_start":1,"cwd":"/","opened_at":"%s"}' "$id" $$ "$at")
  echo "[$rows]" > "$state/active_sessions.json"
}
mkdir -p "$state"
trap 'exit 0' TERM HUP # and what it has open stays in the list
echo "$*" >> "$HOME/started"
id=$(id 0) rows=
previous=
for word; do
  [ "$previous" != --resume ] || id=$word
  previous=$word
done
opens
[ -e "$state/sessions/here/$id" ] || spoken 0
echo "grok is here"
while read -r line; do
  case $line in
    quit)
      echo '[]' > "$state/active_sessions.json"
      exit 0
      ;;
    /new)
      number=$((number + 1))
      id=$(id $number)
      opens
      spoken 0
      ;;
    "/resume "*) id=$(id "${line#/resume }") ;;
    *)
      now
      spoken 3
      echo "answer to $line"
      ;;
  esac
done
