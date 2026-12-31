#!/bin/bash
# Installs the kits on the systems that servers have, by a real ssh to containers, as root and as another user. Sofya has to run
# there, go on after the ssh ends, and be gone after the command that `install` prints. Where it can't be installed, nothing may be
# left. `just test-kits` makes the kits first. `tools/there.sh debian:13/amd64` only tests one system.
# For the other processor Docker needs an emulator: docker run --rm --privileged tonistiigi/binfmt --install amd64
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -eq 0 ]]; then
  native=$(docker version -f '{{.Server.Arch}}')
  set -- {debian:12,debian:13,ubuntu:22.04,ubuntu:24.04}/{arm64,amd64} {fedora:45,alpine:3}/"$native" # emulated, their sshd lets nobody in
fi
cargo build --quiet --locked -p sofya-cli
folder=$(mktemp -d)
box=sofya-there-$$
clean() {
  docker rm -f $box $box-closed > /dev/null 2>&1 || true
  rm -rf "$folder"
}
trap clean EXIT
ssh-keygen -q -t ed25519 -N '' -C test -f "$folder/key"
# With its own settings and known hosts, and none of yours.
on() { /usr/bin/ssh -F "$folder/config" "$@"; }
# The ssh that sofya finds. While `is-slow` exists, it stops after about 1 MB.
cat > "$folder/ssh" <<END
#!/bin/bash
[[ -e "$folder/is-slow" ]] || exec /usr/bin/ssh -F "$folder/config" "\$@"
/usr/bin/ssh -F "$folder/config" "\$@" < <(exec 2> /dev/null perl -e '
  while (\$sent < 1e6 && (\$size = sysread STDIN, \$bytes, 65536)) { \$sent += \$size; syswrite STDOUT, \$bytes }
  sleep 1 while -e "$folder/is-slow"')
END
chmod +x "$folder/ssh"
export PATH=$folder:$PATH SOFYA_STATE_DIR=$folder/state SOFYA_KITS=$PWD/target/kits
mkdir -m 700 "$SOFYA_STATE_DIR"
sofya() { target/debug/sofya-cli --host "$@" < /dev/null; }
fail() { echo "$system, $user: $*" >&2; exit 1; }
# All files in the home there, except those that a login leaves.
home() { on "$1" 'cd && find . ! -name .bash_history ! -name .ash_history' | sort; }
until_it() {
  for _ in {1..150}; do
    if "$@" 2> /dev/null; then return; fi
    sleep 0.2
  done
  fail "it never came to this: $*"
}

# Users whose homes only have so many MB. The kit has 2.3 MB, and its files 5.4.
full=(full1 full3 full6)
make() {
  # shellcheck disable=SC2016 # that's for the container
  docker build --quiet --platform "linux/${1#*/}" --build-arg SYSTEM="${1%/*}" --build-arg KEY="$(< "$folder/key.pub")" -t "$box" - <<'END' > /dev/null
ARG SYSTEM
FROM $SYSTEM
ARG KEY
RUN if command -v apt-get; then apt-get update && apt-get install -y --no-install-recommends openssh-server; \
  elif command -v dnf; then dnf -y install openssh-server tar gzip findutils; \
  else apk add openssh-server; adduser() { command adduser -D "$1"; }; useradd() { shift 3; command adduser -D "$1"; }; fi; \
  ssh-keygen -A && mkdir -p /run/sshd /keys && echo "$KEY" > /keys/all && \
  for user in me closed noexec full1 full3 full6; do \
    useradd -m -s /bin/sh $user && { usermod -p '*' $user 2> /dev/null || sed -i "s/^$user:!/$user:*/" /etc/shadow; }; \
  done; \
  chown root /home/closed && chmod 755 /home/closed
CMD ["/usr/sbin/sshd", "-D", "-e", "-o", "AuthorizedKeysFile=/keys/all", "-o", "PermitRootLogin=yes", "-o", "MaxStartups=100"]
END
}
begin() {
  local name=$1 port
  shift
  docker run -d --rm --init --platform "linux/${system#*/}" --name "$name" -p 127.0.0.1::22 "$@" "$box" > /dev/null
  port=$(docker port "$name" 22/tcp | sed -n '1s/.*://p')
  printf '%s\n' "Host *" "HostName 127.0.0.1" "Port $port" "IdentityFile $folder/key" "IdentitiesOnly yes" "IdentityAgent none" \
    "UserKnownHostsFile $folder/known" "StrictHostKeyChecking accept-new" "LogLevel ERROR" "ConnectTimeout 5" > "$folder/config"
  for one in root me closed noexec "${full[@]}"; do printf 'Host %s\nUser %s\n' "$one" "$one"; done >> "$folder/config"
  until_it on root true
}

# It has to say why it can't be installed, and leave everything as it was.
refuses() {
  local before said
  before=$(home "$user")
  if said=$(sofya "$user" install 2>&1); then fail "it went there: $said"; fi
  grep -q "$1" <<< "$said" || fail "it said: $said"
  [[ $(home "$user") == "$before" ]] || fail "it left something: $(home "$user")"
  echo "  $user: $said"
}

works() {
  local before said pane own
  before=$(home "$user" | grep -vx './\.local\(/bin\|/share\|/state\)\{0,1\}')
  said=$(sofya "$user" install)
  [[ $said == "$user: Sofya is there now"* ]] || fail "$said"
  # shellcheck disable=SC2016 # that's for the other side
  own=$(on "$user" 'cd ~/.local/bin && ls -ln sofya sofya-server | awk "{ print \$1, \$3, \$4 }" | sort -u; id -u; id -g')
  [[ $(tr -s '\n.' ' ' <<< "$own") =~ ^-rwxr-xr-x\ ([0-9]+)\ ([0-9]+)\ ([0-9]+)\ ([0-9]+)\ $ && ${BASH_REMATCH[1]} == "${BASH_REMATCH[3]}" && 
    ${BASH_REMATCH[2]} == "${BASH_REMATCH[4]}" ]] || fail "whose is it: $own"
  pane=$(sofya "$user" new-session -dP -F '#{pane_id}')
  sofya "$user" type -t "$pane" --enter --no-wait 'word=stays'
  sofya "$user" type -t "$pane" --enter --no-wait "echo it-\$word"
  stays() { [[ $(sofya "$user" capture-pane -p -t "$pane") == *it-stays* ]]; }
  until_it stays
  sofya "$user" kill-window -t "$pane"
  sed -n '$s/^[^:]*: //p' <<< "$said" | on "$user" sh
  [[ $(home "$user" | grep -vx './\.local\(/bin\|/share\|/state\)\{0,1\}') == "$before" ]] || fail "it's still there: $(home "$user")"
  echo "  $user: it works, stays and goes away"
}

# Installs, and ends the ssh in the middle with the command after $1.
is_cut() {
  local before install
  before=$(home "$user")
  touch "$folder/is-slow"
  sofya "$user" install > /dev/null 2>&1 &
  install=$!
  halfway() { [[ $(on "$user" 'cat ~/.local/bin/.sofya.*/kit | wc -c') -gt 900000 ]]; }
  until_it halfway
  "${@:2}" || true
  as_before() { [[ $(home "$user") == "$before" ]]; }
  until_it as_before
  rm "$folder/is-slow"
  wait "$install" && fail "it went well?"
  echo "  $user: nothing is left when $1"
}

# Two install at the same time, and the first gives up and removes the folders that it made. The second has to work all the same.
# Something else holds the lock until both wait for it, so that this doesn't depend on luck.
one_gives_up() {
  local before said first second
  before=$(home "$user" | grep -vx './\.local\(/bin\|/share\|/state\)\{0,1\}')
  on "$user" 'touch ~/.theirs && exec flock ~ sh -c "while [ -e ~/.theirs ]; do sleep 0.1; done"' &
  is_taken() { [[ $(on "$user" 'flock -n ~ true; echo $?') == 1 ]]; }
  until_it is_taken
  # shellcheck disable=SC2016 # that's for the container
  wait_there() {
    [[ $(docker exec $box sh -c 'for one in /proc/[0-9]*; do tr "\0" " " < $one/cmdline; echo; done 2> /dev/null' | grep -cx 'flock 0 ') -eq $1 ]]
  }
  sofya "$user" install > /dev/null 2>&1 &
  first=$!
  until_it wait_there 1
  sofya "$user" install > "$folder/second" 2>&1 &
  second=$!
  until_it wait_there 2
  # The oldest `flock` is the one of the first. Its shell only handles the signal once that has ended.
  # shellcheck disable=SC2016 # that's for the container
  docker exec $box sh -c 'for one in $(ls -d /proc/[0-9]* | sort -t / -k 3 -n); do
    [ "$(tr "\0" " " < $one/cmdline)" = "flock 0 " ] || continue
    shell=${one#/proc/}
    until case $(tr "\0" " " < /proc/$shell/cmdline) in "sh -c script="*) true ;; *) false ;; esac; do
      shell=$(awk "{ print \$4 }" /proc/$shell/stat)
    done
    kill -TERM $shell && kill -9 ${one#/proc/}
    break
  done 2> /dev/null'
  wait "$first" && fail "the first went well?"
  on "$user" 'rm ~/.theirs'
  wait "$second" || fail "the other one: $(< "$folder/second")"
  said=$(< "$folder/second")
  [[ $said == "$user: Sofya is there now"* ]] || fail "$said"
  wait
  sed -n '$s/^[^:]*: //p' <<< "$said" | on "$user" sh
  [[ $(home "$user" | grep -vx './\.local\(/bin\|/share\|/state\)\{0,1\}') == "$before" ]] || fail "it's still there: $(home "$user")"
  echo "  $user: one that gives up leaves the other whole"
}

for system; do
  echo "$system"
  if ! docker run --rm --platform "linux/${system#*/}" alpine:3 true 2> /dev/null; then
    echo "  left out: Docker has no emulator for ${system#*/} here"
    continue
  fi
  user=root
  make "$system"
  tmpfs=(--tmpfs "/home/noexec:noexec,mode=777")
  for one in "${full[@]}"; do tmpfs+=(--tmpfs "/home/$one:exec,mode=777,size=${one#full}m"); done
  begin $box "${tmpfs[@]}"
  for user in root me; do works; done
  user=closed refuses "can't write in"
  user=noexec refuses "It doesn't run from"
  for user in "${full[@]}"; do refuses "full\|No space left"; done
  for user in root me; do
    is_cut "whoever sent it ends" pkill -9 -f "ssh -F $folder/config"
    # The rest looks in the list of processes, which is of no use when they're emulated.
    [[ ${system#*/} == "$(docker version -f '{{.Server.Arch}}')" ]] || continue
    one_gives_up
    # shellcheck disable=SC2016 # that's for the container
    is_cut "its sshd ends" docker exec $box sh -c 'for one in /proc/[0-9]*; do
      case $(tr "\0" " " < $one/cmdline) in "sshd-session: '$user'"* | "sshd: '$user'"*) kill -9 ${one#/proc/} ;; esac; done 2> /dev/null'
  done
  docker rm -f $box > /dev/null
  begin $box-closed --read-only --tmpfs /run/sshd --tmpfs /tmp
  # For root, the shell of Alpine only notices when it tries to write.
  for user in root me; do refuses "write in\|Read-only"; done
  docker rm -f $box-closed > /dev/null
  docker rmi -f $box > /dev/null
done
