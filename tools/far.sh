#!/bin/bash
# Tests the commands on another machine with a real ssh: a container with an sshd, and a user for each shell that someone
# may have there. Its port is only open to this machine, and the keys last as long as the test.
set -euo pipefail
cd "$(dirname "$0")/.."
tools/linux.sh build
folder=$(mktemp -d)
box=sofya-far-$$
trap 'docker rm -f "$box" >/dev/null 2>&1; rm -rf "$folder"' EXIT
ssh-keygen -q -t ed25519 -N '' -C test -f "$folder/key"
docker run -d --rm --init --name "$box" -p 127.0.0.1::22 -v "${SOFYA_TARGET:-sofya-target}:/target:ro" -e KEY="$(<"$folder/key.pub")" \
  alpine:3 sh -euc '
    apk add -q --no-cache bash fish openssh-server zsh
    ssh-keygen -q -A
    for shell in bash fish zsh; do
      adduser -D -s "$(command -v $shell)" $shell
      passwd -q -u $shell 2>/dev/null || sed -i "s/^$shell:!/$shell:*/" /etc/shadow
      home=/home/$shell
      mkdir -p $home/.ssh $home/.local/bin
      echo "$KEY" > $home/.ssh/authorized_keys
      cp /target/release/sofya-server $home/.local/bin/
      cp /target/release/sofya-cli $home/.local/bin/sofya
      touch $home/.zshrc
      chown -R $shell $home
    done
    exec /usr/sbin/sshd -D -e -o MaxStartups=100 -o PasswordAuthentication=no' >/dev/null
port=$(docker port "$box" 22/tcp | sed -n '1s/.*://p')
cat > "$folder/config" <<CONFIG
Host bash bash-too fish zsh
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
cargo build --quiet --locked -p sofya-server
SOFYA_TEST_SSH=$folder cargo test --quiet --locked -p sofya-cli --test commands far:: -- --include-ignored --nocapture "$@"
