#!/bin/sh
# Keeps the files that Claude Code does, as far as Sofya looks at them, and writes down how it was started.
state=$HOME/.claude
mkdir -p "$state/sessions" "$state/projects/here"
id() { printf '00000000-0000-4000-8000-%012d' "$$$1"; }
now=$(date +%s)000 number=0 prompted=null
id=$(id 0)
previous=
for word; do
  [ "$previous" != --resume ] || id=$word
  previous=$word
done
note() {
  printf '{"pid":%d,"sessionId":"%s","kind":"%s","startedAt":%s,"promptedAt":%s}' \
    $$ "$id" "${KIND_OF_AGENT:-interactive}" "$now" "$prompted" > "$state/sessions/new.$$"
  mv "$state/sessions/new.$$" "$state/sessions/$$.json"
}
leave() {
  while [ -e "$HOME/busy" ]; do sleep 0.02; done
  rm "$state/sessions/$$.json"
  exit "$1"
}
trap 'leave 143' TERM
trap 'leave 129' HUP
echo "$*" >> "$HOME/started"
note
echo "claude is here"
while read -r line; do
  case $line in
    quit) leave 0 ;;
    /clear)
      number=$((number + 1)) prompted=null
      id=$(id $number)
      echo '{"type":"user","message":{"content":"/clear"}}' > "$state/projects/here/$id.jsonl"
      note
      ;;
    *)
      prompted=$now
      echo '{"type":"user","message":{"content":"\"type\":\"assistant\" \"model\":\"none\""}}' >> "$state/projects/here/$id.jsonl"
      printf '{"message":{"model":"%s","role":"assistant"},"type":"assistant"}\n' "${STANDS_FOR:-claude-any}" \
        >> "$state/projects/here/$id.jsonl"
      note
      echo "answer to $line"
      ;;
  esac
done
leave 129
