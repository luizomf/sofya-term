"""Tries each agent in the real Sofya, with a model that costs nothing, and says where its signs are no longer true.

    python3 tools/agents/try.py [--as-tried] [--built] [--accept] [--quiet] [NAME ...]

`just test-agents` runs this. It takes Docker and nothing else: each agent is installed in an image of its own, at its
current version, and runs in a container with no network, no key and none of your folders. What it asks goes to
`model.py`, and `round.py` says which steps are tried.

`tried.json` has the version of each agent that was tried last, and what is accepted though it isn't right, with the
reason. Whatever else isn't as it should be is said at the end, and then this ends with 1. A step that differs is tried
once more first, since a busy machine can make an agent late. It ends with 2 when it couldn't try, all of them or one
that has no version to take, as without Docker or a network. What each round found is kept in `target/agents`.

--as-tried   the versions of `tried.json`, and not the current ones: to try a change in Sofya against what is known
--built      don't build Sofya for Linux again
--accept     write the versions that were tried to `tried.json`, for the agents whose signs are as before
--quiet      print only what changed
--docs       only see that `docs/agents.md` names the versions of `tried.json`, which `just check` asks
"""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

from agents import AGENTS
from sofya import UNTRIED

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TRIED = HERE / "tried.json"
KEPT = ROOT / "target/agents"
BASE = "sofya-agents"
# For each container: an agent and its tools fit, and one that runs away can't take the machine.
LIMITS = ["--memory", "4g", "--pids-limit", "2000", "--cpus", "2"]
# How many agents are tried at a time.
AT_ONCE = int(os.environ.get("AT_ONCE", "3"))
# How each agent truly is at each step, unless `tried.json` says otherwise, and what Sofya should show then.
USUAL = {
    "trusts": "asks",
    "starts": "at rest",
    "works": "works",
    "answers": "answered",
    "asks": "asks",
    "allowed": "works",
    "ends": "answered",
    "stopped": "stopped",
    "fails": "failed",
    "leaves a command": "answered, a command runs",
    "leaves an agent": "answered, another works",
    "returns": "at rest",
    "back": "its shell died",
}
RIGHT = {
    "at rest": "idle",
    "works": "working",
    "answered": "done",
    "asks": "blocked permission",
    "ran it unasked": "working",
    "stopped": "idle",
    "failed": "error",
    # Whose turn it is: what still runs is told in words, and is no work that somebody waits for.
    "answered, a command runs": "done",
    "answered, another works": "done",
    "waits for the other": "working",
    "waits for the command": "working",
    "has no tool for one": "-",
    UNTRIED: "-",
    "its shell died": "came back",
}
Result = dict[str, Any]
Tried = dict[str, dict[str, Any]]


class TryError(Exception):
    pass


def docker(*arguments: str, given: bytes | None = None) -> str:
    done = subprocess.run(["docker", *arguments], input=given, capture_output=True, check=False)
    if done.returncode:
        raise TryError(done.stderr.decode().strip()[-2000:])
    return done.stdout.decode()


def scripts() -> bytes:
    """What runs in a container, as an archive: Docker on a Mac keeps every file of a shared folder open."""
    archive = io.BytesIO()
    with tarfile.open(fileobj=archive, mode="w") as tar:
        for file in sorted(HERE.glob("*.py")):
            tar.add(file, arcname=file.name)
    return archive.getvalue()


def in_container(image: str, network: str, volume: str, *command: str) -> str:
    """What this prints in a new container of that image, which is gone after it."""
    made = docker("create", "--network", network, *LIMITS, "-u", "me", "-w", "/home/me", "-v", volume, image, *command)
    container = made.strip()
    try:
        docker("cp", "-", f"{container}:/lab", given=scripts())
        return docker("start", "-a", container)
    finally:
        docker("rm", "-f", container)


def versions(names: list[str], tried: Tried, *, as_tried: bool) -> dict[str, tuple[str, str]]:
    """The version of each to try and the command that installs it, or why it waits."""
    words = [f"{name}={tried[name]['version']}" if as_tried and name in tried else name for name in names]
    lines = in_container(BASE, "bridge", "/target", "python3", "/lab/versions.py", *words).splitlines()
    return {name: (version, command) for name, version, command in map(json.loads, lines)}


def image_of(name: str, version: str, install: str) -> str:
    """Makes the image with this version of the agent, unless it's there, and drops those of its other versions.

    What installs it is somebody else's program too, so it runs within the same limits, and not in a build.
    """
    image = f"sofya-agent-{name}:{version}"
    others = docker("images", "--format", "{{.Repository}}:{{.Tag}}", f"sofya-agent-{name}").split()
    if image not in others:
        container = docker("create", *LIMITS, BASE, "sh", "-c", install).strip()
        try:
            docker("start", "-a", container)
            docker("commit", container, image)
        finally:
            docker("rm", "-f", container)
    for other in others:
        if other != image:
            docker("rmi", other)
    return image


def round_of(name: str, image: str, volume: str) -> Result:
    try:
        return json.loads(in_container(image, "none", volume, "python3", "/lab/round.py", name))
    except TryError as why:
        steps = [{"step": step, "true": UNTRIED, "shown": "-"} for step in USUAL]
        return {"steps": steps, "untried": [{"steps": list(USUAL), "why": f"the round broke:\n{why}"}]}


def differences(name: str, result: Result, tried: Tried) -> dict[str, str]:
    """For each step that isn't as `tried.json` has it, what to say of it."""
    accepted = tried.get(name, {}).get("accepted", {})
    shown = {step["step"]: step for step in result["steps"]}
    whys = {step: part["why"] for part in result["untried"] for step in part["steps"]}
    found = {}
    for step, usual in USUAL.items():
        true = accepted.get(step, {}).get("true", usual)
        expected = accepted.get(step, {}).get("shown", RIGHT[true])
        now = shown.get(step)
        unasked = step == "allowed" and shown.get("asks", {}).get("true") == "ran it unasked"
        no_way = step == "returns" and shown.get("back", {}).get("shown") in {"no line", "ran by itself"}
        if unasked or no_way or (step == "trusts" and not AGENTS[name].trust):
            continue
        if now is None:
            found[step] = "wasn't tried"
        elif (now["true"], now["shown"]) != (true, expected) and step in whys:
            found[step] = f"{UNTRIED}: {whys[step]}"
        elif (now["true"], now["shown"]) != (true, expected):
            before = f"`{expected}`" if now["true"] == true else f"{true}: `{expected}`"
            found[step] = f"{now['true']}, and Sofya showed `{now['shown']}`. Before: {before}"
    return found


def tried_twice(name: str, image: str, volume: str, tried: Tried) -> tuple[Result, dict[str, str]]:
    """A round, and what differs in it. Only what differs in a second round too counts."""
    result = round_of(name, image, volume)
    found = differences(name, result, tried)
    if found:
        result = round_of(name, image, volume)
        again = differences(name, result, tried)
        found = {step: what for step, what in again.items() if step in found}
    KEPT.mkdir(parents=True, exist_ok=True)
    (KEPT / f"{name}.json").write_text(json.dumps(result, indent=1))
    return result, found


def table(name: str, version: str, result: Result, tried: Tried, found: dict[str, str]) -> str:
    accepted = tried.get(name, {}).get("accepted", {})
    lines = [f"{AGENTS[name].title} {version}"]
    for step in result["steps"]:
        note = ""
        if step["step"] in found:
            note = "CHANGED"
        elif step["step"] in accepted:
            note = "accepted: " + accepted[step["step"]]["why"]
        lines.append(f"  {step['step']:18}{step['true']:26}{step['shown']:20}{note}".rstrip())
    return "\n".join(lines)


def build(names: list[str], tried: Tried, flags: set[str]) -> tuple[str, dict[str, tuple[str, str]]]:
    """Sofya for Linux and the image that all agents share. Gives the volume with the first, and what to try."""
    if "--built" not in flags:
        # What a build says is of interest only when it fails.
        built = subprocess.run([ROOT / "tools/linux.sh", "build"], capture_output=True, check=False)
        if built.returncode:
            raise TryError(built.stderr.decode()[-3000:])
    target = subprocess.run([ROOT / "tools/linux.sh", "target"], capture_output=True, text=True, check=True).stdout
    docker("build", "-q", "-t", BASE, str(HERE))
    return f"{target.strip()}:/target:ro", versions(names, tried, as_tried="--as-tried" in flags)


def check_docs(tried: Tried) -> None:
    """Fails if what people read names another version of an agent than the one that was tried."""
    page = (ROOT / "docs/agents.md").read_text()
    names = [f"{AGENTS[name].title} {entry['version']}" for name, entry in tried.items()]
    missing = [name for name in names if f"| {name} |" not in page]
    if missing:
        sys.exit(f"docs/agents.md has no row for {', '.join(missing)}, which tools/agents/tried.json says was tried")


def main() -> None:
    flags = {word for word in sys.argv[1:] if word.startswith("--")}
    names = [word for word in sys.argv[1:] if word not in flags] or list(AGENTS)
    tried: Tried = json.loads(TRIED.read_text())
    if "--docs" in flags:
        return check_docs(tried)
    volume, chosen = build(names, tried, flags)
    waits = {name: command for name, (_, command) in chosen.items() if command.startswith("waits:")}
    images = {name: image_of(name, *chosen[name]) for name in names if name not in waits}
    with ThreadPoolExecutor(AT_ONCE) as pool:
        rounds = pool.map(lambda name: tried_twice(name, images[name], volume, tried), images)
        results = dict(zip(images, rounds, strict=True))
    changed = []
    for name, (result, found) in results.items():
        version = chosen[name][0]
        before = tried.get(name, {}).get("version", "never tried")
        if "--quiet" not in flags:
            print(table(name, version, result, tried, found), end="\n\n")
        since = version if before == version else f"{before} → {version}"
        changed += [f"{AGENTS[name].title} {since}, {step}: {what}" for step, what in found.items()]
        if not found and "--accept" in flags:
            tried.setdefault(name, {})["version"] = version
    if "--accept" in flags:
        TRIED.write_text(json.dumps(tried, indent=2, ensure_ascii=False) + "\n")
    # An agent with no version to try wasn't tried, which is no week with nothing to say.
    untried = [f"{AGENTS[name].title} wasn't tried: {why.removeprefix('waits: ')}" for name, why in waits.items()]
    if changed:
        sys.exit("\n".join(["Not as it was when last tried:", *changed, *untried]))
    if untried:
        print("\n".join(untried), file=sys.stderr)
        sys.exit(2)
    return None


try:
    main()
except (TryError, subprocess.CalledProcessError, ValueError) as why:
    print(f"Nothing could be tried:\n{why}", file=sys.stderr)
    sys.exit(2)
