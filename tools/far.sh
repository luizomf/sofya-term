#!/bin/bash
# Tests the commands and the app on another machine with a real ssh: a container with an sshd, and a user for each shell that
# someone may have there, who are a machine each, as Sofya sees it. Its port is only open to this machine, and the keys
# last as long as the test.
# The container also comes back here, by an sshd that listens only to this machine. It begins in the folder of a test, and that's no
# fence: for as long as this runs, the container can run anything here as you.
set -euo pipefail
cd "$(dirname "$0")/.."
tools/linux.sh build
folder=$(mktemp -d)
box=sofya-far-$$
trap 'docker rm -f "$box" >/dev/null 2>&1; [[ ! -e $folder/pid ]] || kill "$(<"$folder/pid")"; rm -rf "$folder"' EXIT
ssh-keygen -q -t ed25519 -N '' -C test -f "$folder/key"
ssh-keygen -q -t ed25519 -N '' -C test -f "$folder/host"
# `$folder/here` says which test is this machine now.
cat > "$folder/enter" <<ENTER
#!/bin/sh
. "$folder/here"
cd "\$here/home" || exit 255
exec env -i HOME="\$here/home" SOFYA_STATE_DIR="\$here" PATH="\$here/home/.local/bin:\$here/far/bin:/usr/bin:/bin" SHELL=/bin/sh \\
  TERM=xterm-256color LANG=en_US.UTF-8 SSH_CONNECTION="\$SSH_CONNECTION" /bin/sh \${SSH_ORIGINAL_COMMAND:+-c "\$SSH_ORIGINAL_COMMAND"}
ENTER
chmod +x "$folder/enter"
back=$((20000 + RANDOM % 20000))
/usr/sbin/sshd -f /dev/null -h "$folder/host" -p "$back" -o ListenAddress=127.0.0.1 -o PidFile="$folder/pid" \
  -o AuthorizedKeysFile="$folder/key.pub" -o StrictModes=no -o UsePAM=no -o PasswordAuthentication=no \
  -o KbdInteractiveAuthentication=no -o ForceCommand="$folder/enter" -E "$folder/sshd.log"
docker run -d --rm --init --name "$box" -p 127.0.0.1::22 -p 127.0.0.1::2222 -v "$(tools/linux.sh target):/target:ro" -e KEY="$(<"$folder/key.pub")" \
  -e PRIVATE="$(<"$folder/key")" -e BACK="$back" -e ME="$(id -un)" --add-host=host.docker.internal:host-gateway \
  alpine:3 sh -euc '
    apk add -q --no-cache bash busybox-extras fish openssh-client openssh-server zsh
    ssh-keygen -q -A
    for shell in bash fish zsh; do
      adduser -D -s "$(command -v $shell)" $shell
      passwd -q -u $shell 2>/dev/null || sed -i "s/^$shell:!/$shell:*/" /etc/shadow
      home=/home/$shell
      mkdir -p $home/.ssh $home/.local/bin
      echo "$KEY" > $home/.ssh/authorized_keys
      cp /target/release/sofya-server $home/.local/bin/
      cp /target/release/sofya-cli $home/.local/bin/sofya
      cp /target/release/sofya-server /usr/local/bin/
      cp /target/release/sofya-cli /usr/local/bin/sofya
      echo "$PRIVATE" > $home/.ssh/key
      chmod 600 $home/.ssh/key
      printf "%s\n" "Host *" "IdentityFile ~/.ssh/key" "StrictHostKeyChecking accept-new" "LogLevel ERROR" \
        "Host bash bash-too" "HostName localhost" "User bash" "Host zsh" "HostName localhost" "User zsh" \
        "Host here" "HostName host.docker.internal" "Port $BACK" "User $ME" > $home/.ssh/config
      touch $home/.zshrc
      chown -R $shell $home
    done
    # The same machine by another key, as one that says the word of another would be.
    ssh-keygen -q -t ed25519 -N "" -f /etc/ssh/second
    /usr/sbin/sshd -p 2222 -f /dev/null -o HostKey=/etc/ssh/second -o PidFile=none -o PasswordAuthentication=no
    exec /usr/sbin/sshd -D -e -o MaxStartups=100 -o AllowTcpForwarding=yes -o PasswordAuthentication=no' >/dev/null
port=$(docker port "$box" 22/tcp | sed -n '1s/.*://p')
second=$(docker port "$box" 2222/tcp | sed -n '1s/.*://p')
cat > "$folder/config" <<CONFIG
Host bash-second
  Port $second
  User bash
  HostKeyAlias second
Host bash bash-too bash-second fish zsh
  HostName 127.0.0.1
  Port $port
  IdentityFile $folder/key
  IdentitiesOnly yes
  IdentityAgent none
  UserKnownHostsFile $folder/known
  StrictHostKeyChecking accept-new
  LogLevel ERROR
Host bash bash-too
  User bash
Host bash-too
  HostName localhost
Host fish
  User fish
Host here
  HostName 127.0.0.1
  Port $back
  IdentityFile $folder/key
  IdentitiesOnly yes
  IdentityAgent none
  UserKnownHostsFile $folder/known
  StrictHostKeyChecking accept-new
  LogLevel ERROR
Host zsh
  User zsh
CONFIG
printf '#!/bin/sh\nexec %q -F %q "$@"\n' "$(command -v ssh)" "$folder/config" > "$folder/ssh"
chmod +x "$folder/ssh"
for _ in {1..120}; do
  "$folder/ssh" fish true 2>/dev/null && break
  sleep 0.5
done
"$folder/ssh" fish true
cargo build --quiet --locked --workspace
export SOFYA_TEST_SSH=$folder
cargo test --quiet --locked -p sofya-cli --test commands -- --include-ignored --nocapture "${@:-far::}"
[[ $(uname) != Darwin ]] || cargo test --quiet --locked -p sofya --test tabs -- --include-ignored --nocapture --test-threads 1 "${@:-matrix::}"
