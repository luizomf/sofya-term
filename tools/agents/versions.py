"""Says which version of each agent to try, and the command that installs it.

    python3 versions.py NAME[=VERSION] ...

The current one is the newest release that is at least a week old, as many wait that long before they take a package.
With a version, it's that one. Prints a line of JSON for each agent: its name, the version, and the command, or `waits`
and why.
"""

from __future__ import annotations

import json
import platform
import re
import shlex
import subprocess
import sys
import urllib.request
from datetime import UTC, datetime, timedelta

from agents import AGENTS

OLD_ENOUGH = timedelta(days=7)
RELEASE = re.compile(r"\d+\.\d+\.\d+")
# What each source calls the processor of this machine.
ARM = platform.machine() in {"aarch64", "arm64"}


def fetch(address: str) -> str:
    if not address.startswith("https://"):
        raise ValueError(address)
    with urllib.request.urlopen(address, timeout=60) as answer:  # noqa: S310, https alone, as checked above
        return answer.read().decode()


def is_old_enough(released: datetime) -> bool:
    return datetime.now(UTC) - released >= OLD_ENOUGH


def number(version: str) -> tuple[int, ...]:
    return tuple(int(part) for part in version.split("."))


def newest(released: dict[str, datetime], most: str | None = None) -> str | None:
    """The newest of these releases that is old enough, and no newer than `most`."""
    old = [version for version, at in released.items() if RELEASE.fullmatch(version) and is_old_enough(at)]
    old = [version for version in old if most is None or number(version) <= number(most)]
    return max(old, key=number, default=None)


def from_npm(package: str, wanted: str | None) -> tuple[str, str]:
    asked = subprocess.run(
        ["npm", "view", package, "time", "dist-tags", "--json"], capture_output=True, text=True, check=True
    )
    known = json.loads(asked.stdout)
    released = {version: datetime.fromisoformat(at) for version, at in known["time"].items()}
    # A package may have releases above the one that it calls the latest, for those who ask for them.
    version = wanted or newest(released, known["dist-tags"]["latest"])
    if version is None or version not in released:
        return wanted or "", f"waits: {package} has no such release"
    return version, f"npm install --global --no-fund --no-audit --no-update-notifier {package}@{version}"


def from_github(repository: str, wanted: str | None) -> tuple[str, str]:
    feed = fetch(f"https://github.com/{repository}/releases.atom")
    entries = re.findall(r"<updated>([^<]+)</updated>\s*(?:<[^t][^>]*>\s*)*<title>v([^<]+)</title>", feed)
    released = {version: datetime.fromisoformat(at) for at, version in entries}
    version = wanted or newest(released)
    if version is None:
        return "", f"waits: no release of {repository} is a week old"
    name = repository.rsplit("/", 1)[1]
    archive = f"{name}-linux-{'arm64' if ARM else 'x64'}.tar.gz"
    base = f"https://github.com/{repository}/releases/download/v{version}"
    sums = fetch(f"{base}/SHA256SUMS")
    found = re.search(rf"^([0-9a-f]{{64}})\s+\*?{re.escape(archive)}$", sums, re.MULTILINE)
    if not found:
        return version, f"waits: no sum for {archive}"
    check = f"echo '{found[1]}  /tmp/{archive}' | sha256sum -c -"
    return version, (
        f"curl -sSfL -o /tmp/{archive} {base}/{archive} && {check}"
        f" && tar -xzf /tmp/{archive} -C /usr/local/bin && rm /tmp/{archive}"
    )


def from_manifest(base: str, wanted: str | None) -> tuple[str, str]:
    """As its installer does. That knows only the current release, so it's that one, however new it is."""
    text = fetch(f"{base}/linux_{'arm64' if ARM else 'amd64'}.json")
    manifest = json.loads(text)
    version, address, total = manifest["version"], manifest["url"], manifest["sha512"]
    if wanted not in {None, version}:
        return wanted or "", f"waits: only {version} can be had"
    # What came from the net goes into a command and into the name of an image.
    if not RELEASE.fullmatch(version) or not re.fullmatch(r"[0-9a-f]{128}", total):
        return "", "waits: its manifest has a version or a sum that is none"
    return version, (
        f"curl -sSfL -o /tmp/agy.tgz {shlex.quote(address)} && echo '{total}  /tmp/agy.tgz' | sha512sum -c -"
        " && tar -xzf /tmp/agy.tgz -C /tmp antigravity && install -m 755 /tmp/antigravity /usr/local/bin/agy"
        " && rm /tmp/agy.tgz /tmp/antigravity"
    )


def main() -> None:
    sources = {"npm": from_npm, "github": from_github, "manifest": from_manifest}
    for word in sys.argv[1:]:
        name, _, wanted = word.partition("=")
        kind, where = AGENTS[name].source.split(":", 1)
        version, command = sources[kind](where, wanted or None)
        print(json.dumps([name, version or "-", command]), flush=True)


main()
