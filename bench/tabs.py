"""Open a window with so many tabs, the last one with a program in front, and the others with a shell that waits.

python3 bench/tabs.py TABS SOFYA PACE COMMAND ARGS...

What Sofya writes down goes to a folder of its own, which leaves with the window. bench/run.sh uses it.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def main() -> None:
    tabs, sofya, pace, *command = sys.argv[1:]
    # Short, since a socket's path can't be long.
    state = Path(tempfile.mkdtemp(prefix="sofya-", dir="/tmp"))
    environment = os.environ | {"SOFYA_STATE_DIR": str(state)}
    first = [sofya, "--font-size", "10.5", "--pace", pace]
    # Those after the first go to the app that runs, and return at once. Their servers are children of
    # the app, by which measure.py finds them: those that `sofya new-session` starts are nobody's.
    asks = [first] + [[sofya, "-e", os.environ["SHELL"]]] * (int(tabs) - 1)
    asks[-1] = [*(first if tabs == "1" else [sofya]), "-e", *command]
    app = subprocess.Popen(asks[0], env=environment)
    for number, ask in enumerate(asks[1:], start=1):
        while len(list(state.glob("panes/*.sock"))) < number:
            time.sleep(0.1)
        subprocess.run(ask, env=environment, check=True)
    app.wait()
    for pane in state.glob("panes/*.json"):
        subprocess.run([sofya, "kill-window", "-t", f"%{pane.stem}"], env=environment, check=False)
    shutil.rmtree(state)


if __name__ == "__main__":
    main()
