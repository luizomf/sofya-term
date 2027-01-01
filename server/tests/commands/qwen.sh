#!/bin/sh
# Keeps the files of Qwen Code that Sofya reads, and writes down how it was started.
state=$HOME/.qwen
id() { printf '00000000-0000-4000-9000-%012d' "$$$1"; }
began=$(date +%s)000 number=0
id=$(id 0)
previous=
for word; do
  [ "$previous" != --resume ] || id=$word
  previous=$word
done
note() {
  chats=$state/projects/$(pwd -P | tr / -)/chats
  mkdir -p "$state/sessions" "$chats"
  printf '{"pid":%d,"sessionId":"%s","cwd":"%s","startedAt":%s,"kind":"tui","ipcToken":"secret"}' \
    $$ "$id" "$(pwd -P)" "$began" > "$state/sessions/new.$$"
  mv "$state/sessions/new.$$" "$state/sessions/$$.json"
}
trap 'exit 0' TERM HUP # and its file stays
echo "$*" >> "$HOME/started"
note
echo "qwen is here"
while read -r line; do
  case $line in
    quit)
      rm "$state/sessions/$$.json"
      exit 0
      ;;
    /clear)
      number=$((number + 1))
      id=$(id $number)
      note
      ;;
    "/cd "*)
      before=$chats/$id.jsonl
      cd "${line#/cd }" || exit
      note
      mv "$before" "$chats"
      ;;
    *)
      echo '{"type":"user"}' >> "$chats/$id.jsonl"
      echo "answer to $line"
      ;;
  esac
done
