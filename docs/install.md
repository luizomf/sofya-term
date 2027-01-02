# Installing Sofya

> **The first download isn't out yet,** so the links on this page find nothing. It will be on
> [the page of releases](https://github.com/luizomf/sofya-term/releases). Until then, [build it](developing.md#build).

**Sofya is an alpha.** Anything may change from one to the next, and something may break on your machine: if it does,
[tell me](https://github.com/luizomf/sofya-term/issues). An update may ask you to end your open shells first. Then
[its notes](https://github.com/luizomf/sofya-term/releases) say so, and those of each one after it, so read the newest before you update.

## Which file do I download?

None, if you'd rather not choose. On a Mac with an Apple chip, or on Linux, paste this in a terminal. It gets the right one, of the newest alpha:

```sh
curl -fsSL https://github.com/luizomf/sofya-term/releases/latest/download/install.sh | sh
```

On Linux it may ask for your password, and for a yes. Then open Sofya from Applications on a Mac, or from the menu of your desktop on Linux.
To update it, do the same again. Anywhere else it only says why it can't.

| Your computer | The file, for those who prefer to do it by hand |
| --- | --- |
| **Mac** with an Apple chip (M1, M2, M3, M4…) | `Sofya-macos-arm64.tar.gz` |
| **Mac** with an Intel chip | none: Sofya doesn't have a download for it |
| **Debian or Ubuntu,** Intel or AMD | `sofya-term-amd64.deb` |
| **Debian or Ubuntu,** ARM | `sofya-term-arm64.deb` |
| **Fedora,** Intel or AMD | `sofya-term-x86_64.rpm` |
| **Fedora,** ARM | `sofya-term-aarch64.rpm` |
| **Windows** | none: Sofya doesn't run there |

Not sure which one you have?

- **Mac:** Apple menu, About This Mac. It says "Apple M…" or "Intel". Sofya needs macOS 13 or newer.
- **Linux:** in a terminal, `uname -m` says `x86_64` for Intel or AMD, and `aarch64` for ARM.
  Sofya needs Debian 12, Ubuntu 22.04 or Fedora 44, or a newer one, and a desktop on Wayland: it doesn't open on X11.
  `echo $XDG_SESSION_TYPE` says which of the two yours is on, and many desktops let you choose where you log in.

If Linux says that it has no `curl`, install that first: `sudo apt install curl`, or `sudo dnf install curl` on Fedora.

To remove Sofya, drag it from Applications to the Trash on a Mac.
On Debian or Ubuntu it's `sudo apt remove sofya-term`, and on Fedora `sudo dnf remove sofya-term`.

`install.sh`, `SHA256SUMS` and the two called "Source code" aren't for you to open.
The line above runs the first, the second is to check the others, and GitHub adds the source code to every release.

## On a Mac

The line above gets the app, sees that it came whole and [who signed it](#what-the-checks-prove), and puts it in Applications. It asks for no password.
You can [read it](../tools/install.sh) first, or do the same by hand, without those two checks:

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

What runs in Sofya goes on, unless the notes said to end it. Quit the app, leaving everything running, and open it again. The old one stays in
`/Applications/.Sofya-before.app` until the next update, since your open shells still run from there.

**If you download it with a browser,** macOS blocks it at first: Apple checks only the apps of developers who pay for that each year, and I
don't. The line at the top of this page avoids all of this, so take that one if you can. To open it all the same, with each version:

1. Open the file, and `Sofya` appears beside it. In the Finder, drag it to Applications before you open it. Until you do, macOS runs it
   from a temporary place, and Sofya only says so and leaves. In any other folder it's a copy for trying things out, with sessions of its own.
2. Open it. macOS says "Sofya" Not Opened: choose Done, and not Move to Trash.

   <img src="pictures/apple-blocks.webp" width="560" alt="The box “Sofya” Not Opened. Apple could not verify that it is free of malware. Its buttons are Move to Trash, in blue, and Done.">

3. In System Settings, Privacy & Security, go down to Security. Beside "Sofya" was blocked to protect your Mac, choose Open Anyway. The button is
   there for about an hour.

   <img src="pictures/apple-settings.webp" width="560" alt="The part Security of Privacy &amp; Security. Under Allow applications from, a line says “Sofya” was blocked to protect your Mac, with the button Open Anyway at its right.">

4. Choose Open Anyway in the box that comes, and type your password.

   <img src="pictures/apple-asks.webp" width="560" alt="The box Open “Sofya”? Don’t open this unless you are certain it is from a trustworthy source. Its buttons are Move to Trash, in blue, Open Anyway, and Done.">

macOS 13 and 14 say this in other words. In the first box choose OK. After Open Anyway type your password, and then choose Open in the box that
comes.

**The first time that a program in a window talks to another machine at home,** macOS 15 or newer asks to *Allow "Sofya" to find devices on
local networks*. It's for what you run there, as in any terminal. If you say no, `ssh` and the like fail in your own network with an error that
doesn't say why. Change it in System Settings, Privacy & Security, Local Network. On macOS 15 the box may say "sofya" if you dragged the app from
your downloads. It's the same one, and System Settings has it as Sofya.

After an update macOS may ask again for what you had [allowed](permissions.md). It does after each build that you make yourself, since that
one has no certificate. The local network has two oddities: macOS asks once more for the shells that stayed open, and from a new one the first
tries may fail with `No route to host`: try again.

## On Linux

The line above gets the package for your system, sees that it came whole, shows the command that installs it, and runs that with `sudo`.
If that brings more of your system's own packages, apt or dnf lists them and asks first. Nothing of ours runs as the administrator.
By hand, on Debian or Ubuntu:

```sh
curl -fLO "https://github.com/luizomf/sofya-term/releases/latest/download/sofya-term-$(dpkg --print-architecture).deb"
sudo apt install "./sofya-term-$(dpkg --print-architecture).deb"
```

On Fedora:

```sh
sudo dnf install "https://github.com/luizomf/sofya-term/releases/latest/download/sofya-term-$(uname -m).rpm"
```

The same again gets a newer one. Another system that is made from one of these may take its package: nobody has tried.
To remove it ends no shell, so end those that you don't want first. [Sofya on Linux](linux.md) has the keys, and what is missing.

## What the checks prove

- **`SHA256SUMS` proves that a file came whole,** as it is on GitHub. It says nothing of who made the file: both are in the same place, and whoever can
  change one there can change the other. By hand, in the folder of the file: `shasum -a 256 --check --ignore-missing SHA256SUMS`, or
  `sha256sum --check --ignore-missing SHA256SUMS` on Linux.
- **The signature of the Mac's app proves that our key signed it,** each program of it, and that nobody changed those since. `install.sh` takes no
  other app, and looks before it runs or replaces anything. It doesn't prove that the app is the newest, or that it does no harm: what others wrote
  and we build with is signed too. And Apple doesn't know our certificate.
- **The packages for Linux have no signature.** For those there's only the sum, and your system installs them with the rights of the
  administrator.

What's left for you to trust is GitHub and the account that this repository belongs to. `install.sh` comes from there too: whoever can put another
app in a release can put another `install.sh` beside it, one that checks nothing. And whoever can change main can have an app signed. If you don't
want to trust that, read the code and [build it yourself](developing.md#build).

To see who signed an app that you got in another way, before you open it, with the 40 letters and digits after `root=` in
[install.sh](../tools/install.sh) in the place of `ROOT`. It says nothing if it's ours:

```sh
codesign --verify --deep --strict -R='identifier "io.github.luizomf.sofya-term" and certificate leaf = H"ROOT"' /Applications/Sofya.app
```

## Back to the alpha before

Each alpha stays on [the page of releases](https://github.com/luizomf/sofya-term/releases). Install the older one over the new one, as above, with its
own address: `releases/download/v0.1.0-alpha.1` instead of `releases/latest/download`. For the one line, put it before
the `sh`:

```sh
curl -fsSL https://github.com/luizomf/sofya-term/releases/latest/download/install.sh |
  SOFYA_FROM=https://github.com/luizomf/sofya-term/releases/download/v0.1.0-alpha.1 sh
```

By hand with `apt`, it's `sudo apt install --allow-downgrades ./FILE`. Your sessions stay, with what runs in them, unless the notes of the newer one
say otherwise.
