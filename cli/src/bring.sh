# shellcheck shell=sh
# Runs on a machine where Sofya may not be yet: see bring.rs. It says which machine that is, and that's all, unless a kit comes then,
# with its date and its sum. Nothing takes its place before all of it is there and runs, and what goes wrong until then
# leaves the machine as it was.
bin=$HOME/.local/bin
share=$HOME/.local/share/sofya
# What this made, the last one first: a folder for the new ones, and others in the home that weren't there.
new='' made='' stage=before turn=''
left='Nothing changed there'

die() {
  echo "$1. $left" >&2
  exit 1
}
# Does this, or gives up with the first thing that it said.
try() { said=$("$@" 2>&1) || die "$(echo "$said" | head -n 1)"; }
is() { [ -e "$bin/$1" ] || [ -L "$bin/$1" ]; }
# How a program in this folder is written down.
line() { echo "$2 $(cksum < "$1/$2")"; }
is_ours() { [ -f "$share/brought" ] && grep -qxF "$(line "$bin" "$1")" "$share/brought"; }
# Whether the folder can be there, by the first above it that is.
is_open() {
  up=$1
  while [ ! -d "$up" ]; do up=$(dirname "$up"); done
  [ -w "$up" ]
}

look() {
  has=none
  case $HOME in
    /?*)
      if { is sofya && ! is_ours sofya; } || { is sofya-server && ! is_ours sofya-server; }; then
        has=other
      elif is sofya && is sofya-server; then
        read -r has < "$share/brought"
      elif ! is sofya && command -v sofya > /dev/null 2>&1; then
        has=other
      fi
      [ "$has" = other ] || { is_open "$bin" && is_open "$share"; } || has=closed
      ;;
    *) has=homeless ;;
  esac
}

look
echo "sofya $(uname -s) $(uname -m) $has $(id -un 2> /dev/null || id -u) $(uname -n) $HOME"
read -r date sum || exit 0

# Another app may bring one at the same time. From here on they take turns, for as long as each runs, and what the other did counts. A
# system or a home where nobody can wait for that goes on without.
turn() {
  [ -z "$turn" ] || return 0
  turn=taken
  if [ -r "$HOME" ]; then
    exec 9< "$HOME"
    timeout -s KILL 30 flock 0 <&9 # whoever leaves hears of no other end
  fi 2> /dev/null
}
# The folders go too, while there's nothing in them, and in its turn: another one may count on them until it's over.
leave() {
  trap '' HUP INT TERM PIPE # it may wait for that turn, and whatever ends it then would leave them
  [ -z "$new" ] || rm -rf "$new"
  [ "$stage" != half ] || rm -f "$bin/sofya" "$bin/sofya-server" "$share/brought"
  [ "$stage" = over ] || {
    turn
    for folder in $made; do rmdir "$HOME/$folder" 2> /dev/null; done
  }
}
folders() {
  for folder in .local .local/bin .local/share .local/share/sofya; do
    if [ -d "$HOME/$folder" ]; then
      continue
    elif said=$(mkdir "$HOME/$folder" 2>&1); then
      made="$folder $made"
    elif [ ! -d "$HOME/$folder" ]; then # and no other of these made it meanwhile
      die "$said"
    fi
  done
}
trap leave EXIT
trap 'exit 1' HUP INT TERM PIPE
umask 022
folders
# Of one that was cut off with no time to clean up, as by a machine that went down.
find "$bin" -maxdepth 1 -type d -name '.sofya.??????' -mmin +60 -exec rm -rf {} + 2> /dev/null
new=$(mktemp -d "$bin/.sofya.XXXXXX" 2>&1) || { said=$new new='' && die "$said"; }
# A network that is gone says nothing, and this would wait with half of it for as long as the sshd does.
said=$(timeout 600 cat 2>&1 > "$new/kit") || die "${said:-It took too long to come}"
[ "$(sha256sum < "$new/kit")" = "$sum  -" ] || die "Only a part of it arrived"
said=$(tar -xzof "$new/kit" -C "$new" 2>&1) || die "It can't be unpacked in $bin, which may be full: $(echo "$said" | head -n 1)"
for program in sofya sofya-server; do
  said=$("$new/$program" --version 2>&1) || die "It doesn't run from $bin: $said"
done

turn
# One that gave up meanwhile took the folders that it had made.
folders
look
case $has in
  none) ;;
  other | closed) die "Something else came to $bin meanwhile" ;;
  *) if [ "$has" -ge "$date" ]; then exit 0; fi ;;
esac

# From one line to the next `brought` knows of whatever is there, also if the machine goes down in between.
sums=$(line "$new" sofya && line "$new" sofya-server)
{ cat "$share/brought" 2> /dev/null || echo 0; } > "$new/both"
if ! echo "$sums" >> "$new/both" || ! printf '%s\n' "$date" "$sums" > "$new/brought"; then die "There's no room for it"; fi
trap '' HUP INT TERM PIPE
[ "$has" != none ] || stage=half
try mv -f "$new/both" "$share/brought"
[ "$stage" = half ] || left='Only a part of it is there now, and the next time puts that right'
try mv -f "$new/sofya-server" "$new/sofya" "$bin/"
try mv -f "$new/brought" "$share/"
stage=over
