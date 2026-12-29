# Installing Sofya

There are two of each. **Stable** is what somebody used for days with nothing broken. **Nightly** is what was done until last night: it
passed the checks, and nobody used it yet. Both have the same files, on
[the page of releases](https://github.com/luizomf/sofya-term/releases):

| File | For |
| --- | --- |
| `Sofya-macos-arm64.tar.gz` | a Mac with an Apple chip, macOS 13 or newer |
| `sofya-term-amd64.deb`, `sofya-term-arm64.deb` | Debian 12 and Ubuntu 22.04, or newer |
| `sofya-term-x86_64.rpm`, `sofya-term-aarch64.rpm` | Fedora 44, or newer |
| `SHA256SUMS` | to see that a file came whole: `shasum -a 256 --check --ignore-missing SHA256SUMS` |

In the commands below, write `releases/download/nightly` in the place of `releases/latest/download` for the nightly. For a Mac with
an Intel chip there is no download: nobody here has one to try it. [Building it](developing.md#build) should do.

## On a Mac

In a terminal, to install it and to get a newer one:

```sh
(
  set -e
  new=$(mktemp -d)
  cd "$new"
  curl -fLO https://github.com/luizomf/sofya-term/releases/latest/download/Sofya-macos-arm64.tar.gz
  tar -xzf Sofya-macos-arm64.tar.gz
  cd /Applications
  rm -rf .Sofya-before.app
  if [ -e Sofya.app ]; then mv Sofya.app .Sofya-before.app; fi
  mv "$new/Sofya.app" .
)
```

What runs in it goes on. Quit the app and open it again for the new one. The one from before stays in `/Applications/.Sofya-before.app` until the next
time, since the shells that began with it still run from there.

**If you download it with a browser,** macOS doesn't open it at first: Apple checks only the apps of who pays for that each year, and Sofya doesn't.
To open it all the same:

1. Open the file, and `Sofya` appears beside it. In the Finder, drag that to Applications before you open it. From anywhere else macOS runs
   it in a place that it makes for the occasion, where Sofya takes itself for a copy on trial, with sessions of its own.
2. Open it. macOS says "Sofya" Not Opened: choose Done.
3. In System Settings, Privacy & Security, go down to Security. Beside "Sofya" was blocked to protect your Mac, choose Open Anyway. The button is
   there for about an hour.
4. Choose Open Anyway in the box that comes, and type your password.

It's the same again with each version that a browser brings. With the command above there is none of this.

Sofya is signed with a certificate of its own, which is how macOS knows that a new version is the same app: what you
[allowed](permissions.md) stays. A build that you make has none, and is another app to macOS.

## On Linux

```sh
curl -fLO https://github.com/luizomf/sofya-term/releases/latest/download/sofya-term-amd64.deb
sudo apt install ./sofya-term-amd64.deb
```

```sh
sudo dnf install https://github.com/luizomf/sofya-term/releases/latest/download/sofya-term-x86_64.rpm
```

The same again gets a newer one. [Sofya on Linux](linux.md) has the keys, and what is missing.

## From nightly back to stable

Install the stable one over it, as above. Only `apt` wants to hear that it's older than what is there: `sudo apt install --allow-downgrades`.

Your sessions stay, with what runs in them: a shell keeps the server that it was born with, and an older app talks to that one as it did to those of
its time. What only the newer app could show isn't there.
