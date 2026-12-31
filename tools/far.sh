#!/bin/bash
# Tests the commands and the app on another machine with a real ssh. That machine is a container with an sshd and a user for each
# shell, and Sofya sees each user as a machine. Its port is only open to this machine, and the keys last as long as the test.
# The container also connects back here, to an sshd that only listens to this machine. That starts in the folder of a test, but isn't
# a sandbox: while this runs, the container can run anything here as you.
set -euo pipefail
cd "$(dirname "$0")/.."
tools/linux.sh build
folder=$(mktemp -d)
box=sofya-far-$$
trap 'docker rm -f "$box" "$box-bare" "$box-again" >/dev/null 2>&1; [[ ! -e $folder/pid ]] || kill "$(<"$folder/pid")"; rm -rf "$folder"' EXIT
ssh-keygen -q -t ed25519 -N '' -C test -f "$folder/key"
ssh-keygen -q -t ed25519 -N '' -C test -f "$folder/host"
# `$folder/here` says which test stands for this machine now.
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
again=$((20000 + RANDOM % 20000))
# Starts a machine with this name. The other arguments go to `docker run`.
machine() {
  docker run -d --init --name "$@" -v "$(tools/linux.sh target):/target:ro" -e KEY="$(<"$folder/key.pub")" \
  -e PRIVATE="$(<"$folder/key")" -e BACK="$back" -e AGAIN="$again" -e ME="$(id -un)" --add-host=host.docker.internal:host-gateway \
  alpine:3 sh -euc '
    [ -e /ready ] || {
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
        "Host here" "HostName host.docker.internal" "Port $BACK" "User $ME" \
        "Host again" "HostName host.docker.internal" "HostKeyAlias again" "Port $AGAIN" "User zsh" > $home/.ssh/config
      touch $home/.zshrc
      chown -R $shell $home
    done
    # The same machine with another host key, as one would be that copies the identity of another.
    ssh-keygen -q -t ed25519 -N "" -f /etc/ssh/second
    touch /ready
    }
    /usr/sbin/sshd -p 2222 -f /dev/null -o HostKey=/etc/ssh/second -o PidFile=none -o PasswordAuthentication=no
    exec /usr/sbin/sshd -D -e -o MaxStartups=100 -o AllowTcpForwarding=yes -o PasswordAuthentication=no' >/dev/null
}
machine "$box" -p 127.0.0.1::22 -p 127.0.0.1::2222
# One that restarts in the middle of a test. It only keeps its port if that is given here.
machine "$box-again" -p "127.0.0.1:$again:22"
# One without Sofya, whose prompts show the user and the machine, as on Debian. It gets a kit that is packed as in `kits.sh`.
docker run -d --rm --init --name "$box-bare" --hostname bare -p 127.0.0.1::22 -e KEY="$(<"$folder/key.pub")" alpine:3 sh -euc '
  apk add -q --no-cache bash openssh-server
  ssh-keygen -q -A
  adduser -D -s /bin/bash me
  passwd -q -u me 2>/dev/null || sed -i "s/^me:!/me:*/" /etc/shadow
  sed -i "s|^\(root:.*:\).*|\1/bin/bash|" /etc/passwd
  mkdir /keys && echo "$KEY" > /keys/all
  for home in /root /home/me; do echo "PS1=\"\\u@\\h:\\w\\$ \"" > $home/.bash_profile; done
  exec /usr/sbin/sshd -D -e -o AuthorizedKeysFile=/keys/all -o PermitRootLogin=yes -o PasswordAuthentication=no' >/dev/null
mkdir "$folder/kits"
docker exec "$box" sh -c 'mkdir /kit && cp /target/release/sofya-cli /kit/sofya && cp /target/release/sofya-server /kit/ && tar -cz -C /kit sofya sofya-server' \
  > "$folder/kits/kit"
for kind in x86_64 aarch64; do cp "$folder/kits/kit" "$folder/kits/$kind.tar.gz"; done # it's for this one, whichever that is
sum=$(shasum -a 256 "$folder/kits/kit" | cut -d ' ' -f 1)
printf '%s\n' 100 "x86_64 $sum" "aarch64 $sum" > "$folder/kits/about"
port=$(docker port "$box" 22/tcp | sed -n '1s/.*://p')
bare=$(docker port "$box-bare" 22/tcp | sed -n '1s/.*://p')
second=$(docker port "$box" 2222/tcp | sed -n '1s/.*://p')
cat > "$folder/config" <<CONFIG
Host bare
  User root
Host bare-me
  User me
Host bare bare-me
  HostName 127.0.0.1
  HostKeyAlias bare
  Port $bare
  IdentityFile $folder/key
  IdentitiesOnly yes
  IdentityAgent none
  UserKnownHostsFile $folder/known
  StrictHostKeyChecking accept-new
  LogLevel ERROR
Host bash-second
  Port $second
  User bash
  HostKeyAlias second
Host again
  Port $again
  User zsh
  HostKeyAlias again
Host again bash bash-too bash-second fish zsh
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
for _ in {1..120}; do
  "$folder/ssh" again true 2>/dev/null && break
  sleep 0.5
done
"$folder/ssh" again true
for _ in {1..120}; do
  "$folder/ssh" bare true 2>/dev/null && break
  sleep 0.5
done
cargo build --quiet --locked --workspace
export SOFYA_TEST_SSH=$folder SOFYA_TEST_AGAIN=$box-again
cargo test --quiet --locked -p sofya-cli --test commands -- --include-ignored --nocapture "${@:-far::}"
[[ $(uname) != Darwin ]] || cargo test --quiet --locked -p sofya --test tabs -- --include-ignored --nocapture --test-threads 1 "${@:-matrix::}"
