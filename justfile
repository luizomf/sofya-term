# `just check` before every push; `just setup` once in a new clone.

set shell := ["bash", "-euo", "pipefail", "-c"]

# The crates for macOS alone are left out elsewhere: their tests do nothing there.
crates := "--workspace" + if os() == "macos" { "" } else { " --exclude sofya-app --exclude sofya-canvas --exclude sofya-insert --exclude sofya-notify" }

# What a push needs. Each line stands alone: run the one that failed until it passes.
check: format lint agents folders python shell workflows spelling dependencies messages test app-try history

# What can be fixed by itself
fix:
    cargo clippy --fix --allow-dirty --allow-staged {{ crates }} --all-targets --locked
    cargo fmt
    ruff check --quiet --fix-only .
    ruff format --quiet .
    typos --write-changes

[private]
format:
    @cargo fmt --check -- -l || { echo "not formatted: run just fix"; exit 1; }

# Leaves out Clippy's advice to turn a lint off: CLAUDE.md has a better one.
[private]
lint:
    @cargo clippy --quiet {{ crates }} --all-targets --locked -- -D warnings 2>&1 | sed '/= help: to override/d; /= help: for further/d'
    @RUSTDOCFLAGS="-D warnings" cargo doc --quiet {{ crates }} --no-deps --document-private-items --locked

# Each agent is known in one file
[private]
agents:
    @tools/agents.sh
    @python3 tools/agents/try.py --docs

# No two tests of a crate keep their files in one folder
[private]
folders:
    @tools/folders.sh

[private]
python:
    @ruff format --quiet --diff . || { echo "not formatted: run just fix"; exit 1; }
    @ruff check --quiet --output-format concise .
    @mkdir -p target
    @ty check --output-format concise . > target/ty.txt 2>&1 || { cat target/ty.txt; exit 1; }

# ShellCheck can't read zsh, so zsh checks the syntax of those.
[private]
shell:
    @shellcheck --format gcc server/src/bashenv bench/*.sh cli/src/*.sh tools/*.sh tools/linux/*.sh .githooks/*
    @for file in bench/*.zsh; do zsh -n "$file" || exit; done

# Among other things, that actions are pinned by commit, and that no job has more permissions than it needs.
[private]
workflows:
    @actionlint
    @mkdir -p target
    @zizmor --quiet --offline --no-progress .github > target/zizmor.txt 2>&1 || { cat target/zizmor.txt; exit 1; }

[private]
spelling:
    @typos --format brief

# Licenses, known holes, where the code comes from, and what nothing uses
[private]
dependencies:
    @mkdir -p target
    @cargo deny --locked --log-level error check --hide-inclusion-graph > target/deny.txt 2>&1 || { cat target/deny.txt; exit 1; }
    @cargo about generate --workspace --locked --fail -o target/crates.txt tools/notices.hbs > target/about.txt 2>&1 || { cat target/about.txt; exit 1; }
    @cargo shear --locked > target/shear.txt 2>&1 || { cat target/shear.txt; exit 1; }

# The open shells of whoever has a release speak its messages, so those keep their bytes. `wire/src/lib.rs` says how to add one.
[private]
messages:
    @tools/messages.sh

[private]
test:
    @cargo test --quiet --no-fail-fast {{ crates }} --locked > target/test.txt 2>&1 || { grep -vE '^(running|\.+|test result: ok|$)' target/test.txt; exit 1; }

# On a Mac: that it takes the programs of the app for one, as tools/one-app.sh says. After `test`, which builds them.
[private]
app-try:
    @{{ if os() == "macos" { "tools/bundle.sh try 2>&1 | { grep -v 'replacing existing signature' || true; }" } else { "true" } }}

# Whoever gets the repository gets every commit of it: no secrets, no paths of someone's home.
[private]
history:
    @gitleaks git --no-banner --redact --log-level error --verbose .
    @found=$(git log -E --grep='/(Users|home)/[a-z]|claude\.ai/code/' --format='%h %s'); [ -z "$found" ] || { echo "$found"; echo "a path or a private link in these messages: reword them before the push"; exit 1; }

# The slow tests: a window's worth of new characters in every frame, and 200 MB of output. What
# `responsible` ignores are steps of its test, which alone would wait for someone to give permission.
test-slow:
    cargo test --release {{ crates }} --exclude sofya-responsible --locked -- --ignored --nocapture

# target/Sofya.app, to open from the Dock
app:
    tools/bundle.sh

# target/kits: the server and the commands for any Linux, which the app puts on machines that have none
kits:
    tools/kits.sh

# Those, by a real ssh, on what people have on a server, on both kinds of processor: installed, used and removed, and cut halfway
test-kits: kits
    tools/there.sh

# target/packages, a .deb and a .rpm, in Docker, for each Debian, Ubuntu and Fedora still in support
packages:
    tools/packages.sh

# Those, installed, used and removed in a clean container of each of them
test-packages:
    tools/packages.sh test

# target/rpm/sofya-term-VERSION.rpm, for the Fedora of this machine, with no Docker
rpm:
    tools/rpm.sh

# The app itself on Linux, on a desktop that nobody sees: it takes KDE's KWin, ksmserver and kdialog, wl-clipboard, and D-Bus and GTK 4 for Python
test-desktop:
    cargo build --quiet --locked -p sofya -p sofya-cli -p sofya-server
    /usr/bin/python3 window/tests/desktop.py

# What works without a window, tested on Linux in Docker
test-linux:
    tools/linux.sh

# The commands on another machine, by a real ssh to a container, with the link cut on the way
test-far:
    tools/far.sh

# Each agent at its current version in the real Sofya, in Docker, with a made-up model: where a sign is no longer true
test-agents *arguments:
    python3 tools/agents/try.py {{ arguments }}

# Memory, CPU and speed, beside another terminal: just bench sofya ghostty
bench *terminals="sofya":
    cargo build --release --locked
    bench/run.sh {{ terminals }}

# What `check` runs, and the hook that runs it before each push
setup:
    brew install --quiet actionlint cargo-about cargo-deny cargo-shear gitleaks ruff shellcheck ty typos-cli zizmor
    git config core.hooksPath .githooks
