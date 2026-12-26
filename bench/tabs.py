"""Open a window with ten tabs, one of them with a program in front and nine shells that wait.

python3 bench/tabs.py SOFYA PACE COMMAND ARGS...

It leaves the notes that such a window would have left before the Mac was turned off, in a
directory of its own, and Sofya does the rest. bench/run.sh uses it to see what tabs cost.
"""

import contextlib
import os
import shutil
import signal
import subprocess
import sys
import tempfile
from pathlib import Path

TABS = 10
# Where the window of `just bench sofya` was.
LAST = Path.home() / ".local/state/sofya-dev/bench.window"


def main() -> None:
    sofya, pace, *command = sys.argv[1:]
    # Short, since a socket's path can't be long.
    runtime = Path(tempfile.mkdtemp(prefix="sofya-", dir="/tmp"))
    sessions = runtime / "sofya-dev"
    sessions.mkdir(mode=0o700)
    for order in range(TABS):
        front = order == TABS // 2
        note = [f"another-start 1 {order} {int(front)}", "", *(command if front else [])]
        (sessions / f"{order + 2}.tab").write_text("\0".join(note))
        # On the same screen as the window with one tab: not all of them draw as often.
        if LAST.exists():
            shutil.copy(LAST, sessions / f"{order + 2}.window")
    environment = os.environ | {"XDG_RUNTIME_DIR": str(runtime)}
    subprocess.run([sofya, "--font-size", "10.5", "--pace", pace], env=environment, check=False)
    for lock in sessions.glob("*.lock"):
        with contextlib.suppress(ProcessLookupError, ValueError):
            if lock.with_suffix(".sock").exists():
                os.kill(int(lock.read_text().split()[0]), signal.SIGTERM)
    shutil.rmtree(runtime)


if __name__ == "__main__":
    main()
