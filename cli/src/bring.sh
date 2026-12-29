# shellcheck shell=sh
# Runs on a machine where Sofya may not be yet: see bring.rs. It says which machine that is, and that's all, unless a kit comes then,
# with its date and its sum. Nothing takes its place before all of it is there and runs, and what goes wrong until then
# leaves the machine as it was.
bin=$HOME/.local/bin
share=$HOME/.local/share/sofya
# What this made, the last one first: a folder for the new ones, and others in the home that weren't there.
new='' made='' stage=before

die() {
  echo "$1. Nothing changed there" >&2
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
echo "sofya $(uname -s) $(uname -m) $has $(id -un 2> /dev/null || id -u) $(uname -n) $HOME"
read -r date sum || exit 0

# The folders go too, while there's nothing in them.
leave() {
  [ -z "$new" ] || rm -rf "$new"
  [ "$stage" != half ] || rm -f "$bin/sofya" "$bin/sofya-server" "$share/brought"
  [ "$stage" = over ] || for folder in $made; do rmdir "$HOME/$folder" 2> /dev/null; done
}
trap leave EXIT
trap 'exit 1' HUP INT TERM PIPE
umask 022
for folder in .local .local/bin .local/share .local/share/sofya; do
  [ -d "$HOME/$folder" ] || { try mkdir "$HOME/$folder" && made="$folder $made"; }
done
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

# From one line to the next `brought` knows of whatever is there, also if the machine goes down in between.
sums=$(line "$new" sofya && line "$new" sofya-server)
{ cat "$share/brought" 2> /dev/null || echo 0; } > "$new/both"
if ! echo "$sums" >> "$new/both" || ! printf '%s\n' "$date" "$sums" > "$new/brought"; then die "There's no room for it"; fi
trap '' HUP INT TERM PIPE
[ "$has" != none ] || stage=half
try mv -f "$new/both" "$share/brought"
try mv -f "$new/sofya-server" "$new/sofya" "$bin/"
try mv -f "$new/brought" "$share/"
stage=over
