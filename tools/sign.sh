#!/bin/bash
# Signs an app that bundle.sh made with Sofya's own certificate, in place: tools/sign.sh APP. The key comes in SOFYA_KEY, a .p12
# in base64, and SOFYA_KEY_PASSWORD, in plain letters and digits.
#
# macOS ties what a user allowed to the app's identifier and certificate. Without a certificate it uses the hash of the build, so each
# new build asks for everything again. Apple doesn't know this certificate, so macOS still blocks an app that a browser downloaded.
#
# tools/sign.sh new FILE.p12 makes another certificate, with the password in SOFYA_KEY_PASSWORD, and prints the line for
# tools/install.sh, which takes no app with another one. After that, macOS asks every user again.
set +x -euo pipefail # a trace would print the key
umask 077
root=$(sed -n 's/^root=//p' "$(dirname "$0")/install.sh")
id=io.github.luizomf.sofya-term

die() { echo "sign.sh: $*" >&2; exit 1; }
[[ ${SOFYA_KEY_PASSWORD:-} =~ ^[A-Za-z0-9]{32,}$ ]] || die "SOFYA_KEY_PASSWORD takes 32 letters and digits or more"
tmp=$(mktemp -d)
keychain=$tmp/sign.keychain-db
# Deleting the keychain also removes it from the list that macOS searches.
trap 'security delete-keychain "$keychain" > /dev/null 2>&1 || true; rm -rf "$tmp"' EXIT

if [[ ${1:-} == new ]]; then
  file=${2:?where to write it}
  [[ ! -e $file ]] || die "$file is there already"
  [[ $(openssl version) == OpenSSL* ]] || die "it takes the openssl of Homebrew: that of macOS leaves things out"
  # All of these are needed: otherwise codesign doesn't find the certificate, or ties the app to something else.
  openssl req -x509 -newkey rsa:3072 -sha256 -days 10950 -noenc -subj "/CN=Sofya Term/O=Sofya Term" \
    -addext basicConstraints=critical,CA:FALSE -addext keyUsage=critical,digitalSignature \
    -addext extendedKeyUsage=critical,codeSigning -keyout "$tmp/key" -out "$tmp/certificate" 2> /dev/null
  openssl pkcs12 -export -name "Sofya Term" -inkey "$tmp/key" -in "$tmp/certificate" -out "$file" \
    -passout env:SOFYA_KEY_PASSWORD
  echo "root=$(openssl x509 -in "$tmp/certificate" -outform der | shasum | cut -d ' ' -f 1)"
  exit
fi

app=${1:?the app}
[[ -f $app/Contents/Info.plist ]] || die "no app: $app"
[[ $root =~ ^[0-9a-f]{40}$ ]] || die "tools/install.sh names no certificate yet: see docs/releasing.md"
export -n SOFYA_KEY SOFYA_KEY_PASSWORD
base64 --decode <<< "${SOFYA_KEY:?}" > "$tmp/key.p12"

# Through a pipe, since `ps` shows arguments, and without output, since an error may repeat them. If a step fails this stops, or
# codesign would ask for a password on the screen.
step() { printf '%s\n' "$2" | security -i > /dev/null 2>&1 || die "couldn't $1"; }
lock=$(uuidgen)
step "make a keychain" "create-keychain -p $lock \"$keychain\""
step "open it" "unlock-keychain -p $lock \"$keychain\""
step "read the key" "import \"$tmp/key.p12\" -k \"$keychain\" -f pkcs12 -P $SOFYA_KEY_PASSWORD -T /usr/bin/codesign"
step "let codesign use it" "set-key-partition-list -S apple-tool:,apple:,codesign: -s -k $lock \"$keychain\""
# On macOS 26 codesign only finds keychains in that list, whatever --keychain says. On 27 this isn't needed.
listed=()
while IFS= read -r one; do listed+=("$one"); done < <(security list-keychains -d user | sed 's/^ *"//; s/"$//')
security list-keychains -d user -s ${listed[@]+"${listed[@]}"} "$keychain"
grep -qi "$root" <<< "$(security find-identity -p codesigning "$keychain")" || die "that key isn't the one of $root"

# The app comes last, since its signature covers the rest. one-app.sh says why the server has the app's identifier.
sign() { codesign --force --sign "$root" --keychain "$keychain" --timestamp=none "$@"; }
sign --identifier $id "$app/Contents/MacOS/sofya-server"
sign --identifier $id "$app"

# As install.sh asks for it
codesign --verify --deep --strict -R="identifier \"$id\" and certificate leaf = H\"$root\"" "$app"
is() { codesign --verify -R="identifier \"$1\" and certificate root = H\"$root\"" "$2"; }
is $id "$app"
is $id "$app/Contents/MacOS/sofya-server"
"$(dirname "$0")/one-app.sh" "$app"
grep -qF "certificate root = H\"$root\"" <<< "$(codesign -d -r- "$app" 2> /dev/null)" || die "macOS would tie it to something else"
echo "signed: $app"
