"""Measure a terminal from outside, keep the numbers and say what got worse.

    python3 bench/measure.py NAME ROOT_EXECUTABLE -- COMMAND THAT OPENS THE TERMINAL ...

bench/run.sh knows the commands. In them, `{run}` stands for the workload to run inside the
terminal, as separate arguments, and `{pace}` for a file where the terminal may log its frames.
Every process whose executable lives in the same bundle as ROOT_EXECUTABLE (or whose path
starts like it) counts; the shell and what it runs don't.

FILM and TERMBENCH in the environment are programs to run in it, and ONLY=film leaves out the rest.
With GRID="ROWS COLS", a window of any other size is refused.

Memory is the physical footprint, the number `footprint` and Activity Monitor show. CPU is
the growth of user plus system time over the wall time of a phase, 100% being one core. A slow
core takes longer for the same work, and a Mac that's nearly idle picks a core and its clock as it
likes: `gcycles` and `joules`, which the kernel also counts, say whether it was more work.
macOS only, standard library only.
"""

import contextlib
import ctypes
import json
import os
import shlex
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import UTC, datetime
from itertools import pairwise
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRATCH = HERE.parent / ".scratch"
FILE = SCRATCH / "large.txt"
FILE_LINES = 1_200_000  # about 100 MB
KEPT = HERE / "results.jsonl"
WORSE = 1.15  # less than this is noise
BUSY = 3.5  # of load; the terminal alone makes about 2.5
GRID = os.environ.get("GRID", "")
RUSAGE_INFO_V6 = 6
PROC_PIDPATHINFO_MAXSIZE = 4096

libc = ctypes.CDLL("/usr/lib/libSystem.dylib")


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


class Usage(ctypes.Structure):
    """`rusage_info_v6` in <sys/resource.h>, with what isn't used here as padding."""

    _fields_ = [
        ("uuid", ctypes.c_uint8 * 16),
        ("user_time", ctypes.c_uint64),
        ("system_time", ctypes.c_uint64),
        ("wakeups", ctypes.c_uint64 * 2),
        ("pageins", ctypes.c_uint64),
        ("wired_size", ctypes.c_uint64),
        ("resident_size", ctypes.c_uint64),
        ("footprint", ctypes.c_uint64),
        ("other", ctypes.c_uint64 * 22),
        ("cycles", ctypes.c_uint64),
        ("others", ctypes.c_uint64 * 9),
        ("nanojoules", ctypes.c_uint64),
        ("rest", ctypes.c_uint64 * 32),
    ]


timebase = Timebase()
libc.mach_timebase_info(ctypes.byref(timebase))


Used = tuple[float, float, float]
"""Since a program started: seconds of CPU, billions of cycles, joules."""


def usage(pid: int) -> tuple[Used, float] | None:
    """That, and its footprint in MB, or None if it's gone."""
    info = Usage()
    if libc.proc_pid_rusage(pid, RUSAGE_INFO_V6, ctypes.byref(info)) != 0:
        return None
    ticks = (info.user_time + info.system_time) * timebase.numer / timebase.denom
    return (ticks / 1e9, info.cycles / 1e9, info.nanojoules / 1e9), info.footprint / 2**20


def executable(pid: int) -> str:
    path = ctypes.create_string_buffer(PROC_PIDPATHINFO_MAXSIZE)
    return path.value.decode() if libc.proc_pidpath(pid, path, len(path)) > 0 else ""


def descendants(root: int) -> list[int]:
    rows = subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True, check=True).stdout
    children: dict[int, list[int]] = {}
    for row in rows.splitlines():
        pid, parent = map(int, row.split())
        children.setdefault(parent, []).append(pid)
    found = [root]
    for pid in found:
        found.extend(children.get(pid, []))
    return found


def root_of(shell: int, wanted: str) -> int:
    """The terminal is the topmost ancestor of its own shell that runs `wanted`."""
    pid = shell
    while pid > 1:
        if executable(pid) == wanted:
            return pid
        out = subprocess.run(["ps", "-o", "ppid=", "-p", str(pid)], capture_output=True, text=True, check=True)
        pid = int(out.stdout)
    sys.exit(f"no {wanted} above the shell")


def make_file() -> None:
    SCRATCH.mkdir(exist_ok=True)
    if not FILE.exists():
        words = "the quick brown fox jumps over the lazy dog while nobody is looking at all"
        with FILE.open("w") as out:
            out.writelines(f"{n:07d} {words}\n" for n in range(FILE_LINES))


def wait_for(path: Path, seconds: float = 30) -> str:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if path.exists() and (text := path.read_text().strip()):
            return text
        time.sleep(0.1)
    sys.exit(f"{path.name} never came: the terminal did not run the workload")


Sample = tuple[float, Used, float]
"""When, what was used until then, and the memory in MB."""


def phases_of(run: Path) -> list[tuple[float, str]]:
    return [(float(at), what) for at, what in (line.split() for line in read(run / "phases").splitlines())]


def watch(root: int, bundle: str, run: Path, look: Path) -> tuple[list[Sample], set[str], int]:
    """Samples the terminal until the workload ends. Returns its windows and processes too."""
    samples: list[Sample] = []
    seen: set[str] = set()
    used: dict[int, Used] = {}
    count = 0
    next_look = 0.0
    while not (phases := phases_of(run)) or phases[-1][1] != "done":
        now = time.time()
        memory = 0.0
        count = 0
        for pid in descendants(root):
            if executable(pid).startswith(bundle) and (got := usage(pid)):
                used[pid], footprint = got  # a dead process keeps what it had used
                memory += footprint
                count += 1
        cpu, cycles, joules = (sum(each) for each in zip(*used.values(), strict=True))
        samples.append((now, (cpu, cycles, joules), memory))
        if now > next_look:
            seen.add(subprocess.run([look, str(root)], capture_output=True, text=True, check=True).stdout.strip())
            next_look = now + 5
        time.sleep(0.5)
    return samples, seen, count


def summary(samples: list[Sample], start: float, end: float) -> dict[str, float | str]:
    seconds = round(end - start, 2)
    match [sample for sample in samples if start <= sample[0] <= end]:
        case [first, *_, last] as inside:
            wall = last[0] - first[0]
            cpu, cycles, joules = (after - before for before, after in zip(first[1], last[1], strict=True))
            return {
                "seconds": seconds,
                "cpu_percent": round(100 * cpu / wall, 2),
                "cpu_seconds": round(cpu, 2),
                "gcycles": round(cycles, 2),
                "joules": round(joules, 2),
                "mb_median": round(statistics.median(sample[2] for sample in inside)),
                "mb_max": round(max(sample[2] for sample in inside)),
            }
        case _:
            return {"seconds": seconds, "note": "too short to sample"}


def main() -> None:
    name, wanted, _, *command = sys.argv[1:]
    make_file()
    look = SCRATCH / "windows"
    if not look.exists():
        subprocess.run(["swiftc", "-O", HERE / "windows.swift", "-o", look], check=True)

    run = Path(tempfile.mkdtemp(prefix=f"{name}-", dir=SCRATCH))
    tools = (f"{name}={shlex.quote(os.environ.get(name, ''))}\n" for name in ("FILM", "ONLY", "TERMBENCH"))
    (run / "tools").write_text("".join(tools))
    workload = ["/bin/zsh", "-f", str(HERE / "workload.zsh"), str(run), str(FILE)]
    command = [part.replace("{pace}", str(run / "pace")) for part in command]
    at = command.index("{run}")
    load = os.getloadavg()[0]
    subprocess.Popen(command[:at] + workload + command[at + 1 :], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    shell = int(wait_for(run / "shell"))
    root = root_of(shell, wanted)
    if (size := wait_for(run / "size")) != GRID != "":
        os.kill(root, signal.SIGTERM)
        sys.exit(f"the grid is {size}, not {GRID}")
    samples, seen, count = watch(root, wanted.split("/Contents/")[0], run, look)
    (run / "samples").write_text(json.dumps(samples))
    phases = phases_of(run)
    result = {
        "name": name,
        "load_before": round(load, 2),
        "size": size,
        "processes": count,
        "window": sorted(seen),
        "phases": {phase: summary(samples, start, end) for (start, phase), (end, _) in pairwise(phases)},
    }
    frames = [float(line.split()[0]) / 1000 for line in read(run / "pace").splitlines()]
    result["scenes"] = json.loads(read(run / "scenes") or "{}")
    for scene in result["scenes"].values():
        if isinstance(scene, dict):
            scene["drawn"] = pace(frames, *scene.pop("during"))
    started = {phase: at for at, phase in phases}
    if "film" in started:
        result["pace"] = pace(frames, started["film"] + 1, started["film"] + 59)
    with contextlib.suppress(ProcessLookupError):
        os.kill(root, signal.SIGTERM)
    result["load_after"] = round(os.getloadavg()[0], 2)
    keep(result)


def read(path: Path) -> str:
    return path.read_text() if path.exists() else ""


def pace(frames: list[float], start: float, end: float) -> dict[str, float]:
    """The frames drawn in that time, and the gaps between them in ms. Only our window says when it draws."""
    frames = [at for at in frames if start <= at <= end]
    gaps = sorted(1000 * (after - before) for before, after in pairwise(frames))
    if not gaps:
        return {}
    return {
        "fps": round(len(gaps) / (frames[-1] - frames[0]), 2),
        "p99_ms": round(gaps[int(0.99 * len(gaps))], 1),
        "max_ms": round(gaps[-1], 1),
    }


def said(*command: str) -> str:
    return subprocess.run(command, capture_output=True, text=True, check=True, cwd=HERE).stdout.strip()


def flat(result: dict, prefix: str = "") -> dict[str, float]:
    numbers = {}
    for key, value in result.items():
        if isinstance(value, dict):
            numbers |= flat(value, f"{prefix}{key}.")
        elif isinstance(value, int | float) and not isinstance(value, bool):
            numbers[prefix + key] = value
    return numbers


def load(result: dict) -> float:
    return max(result["load_before"], result.get("load_after", 0))


def keep(result: dict) -> None:
    """Appends to results.jsonl, and compares with the last quiet run of the same terminal on the same chip."""
    result = {
        "at": datetime.now(UTC).isoformat(timespec="seconds"),
        "commit": said("git", "describe", "--always", "--dirty"),
        "chip": said("sysctl", "-n", "machdep.cpu.brand_string"),
    } | result
    lines = KEPT.read_text().splitlines() if KEPT.exists() else []
    same = [
        old
        for old in map(json.loads, lines)
        if (old["name"], old["chip"]) == (result["name"], result["chip"])
        and old["phases"].keys() >= result["phases"].keys()
        and load(old) <= BUSY
    ]
    before = flat(same[-1]) if same else {}
    for key, now in flat(result).items():
        old = before.get(key)
        more_is_better = key.endswith("fps")
        # Below these, a change of 15% says nothing.
        floor = {"cpu_percent": 1, "mb_median": 5, "mb_max": 20, "seconds": 0.8, "cpu_seconds": 0.5, "joules": 0.5}.get(
            key.rsplit(".", 1)[-1], 1
        )
        # With a fixed amount of work, busier only means done sooner: its seconds tell.
        judged = old is not None and key not in {"phases.file.cpu_percent", "phases.scenes.cpu_percent"}
        worse = judged and abs(now - old) > floor and (old > now * WORSE if more_is_better else now > old * WORSE)
        print(f"{key:36} {now:>10} {'' if old is None else old:>10} {'WORSE' if worse else ''}".rstrip())
    if load(result) > BUSY:
        print(f"The machine was busy, with a load of {load(result)}: run it again before believing any of this.")
    with KEPT.open("a") as out:
        out.write(json.dumps(result) + "\n")


if __name__ == "__main__":
    main()
