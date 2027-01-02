"""Open a window with so many tabs, the last one with a program in front, and the others with a shell that waits.

python3 bench/tabs.py TABS SOFYA PACE COMMAND ARGS...

With `split` in the place of TABS it's one tab with four shells side by side, and the program in the last of them.
Only the keys of the app make servers that are its children, so macOS asks once if the terminal may press them.

What Sofya writes down goes to a folder of its own, which leaves with the window. bench/run.sh uses it.
"""

import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SPLITS = 4


def split(sofya: str, state: Path, environment: dict[str, str], command: list[str]) -> None:
    """Two by two, as the keys do it, and then the program in the last one."""
    beside, below = 'keystroke "d" using command down', 'keystroke "d" using {shift down, command down}'
    to_the_left = "key code 123 using {option down, command down}"
    for shells, keys in enumerate([[beside], [below], [to_the_left, below]], start=1):
        until_there_are(shells, state)
        for key in keys:
            press(key)
    until_there_are(SPLITS, state)
    typed = [sofya, "type", "-t", f"%{SPLITS}", "--enter", "--no-wait", f"exec {shlex.join(command)}"]
    subprocess.run(typed, env=environment, check=True)


def until_there_are(shells: int, state: Path) -> None:
    while len(list(state.glob("panes/*.sock"))) < shells:
        time.sleep(0.1)
    time.sleep(2)  # the last one may still be reading what it starts with


def press(key: str) -> None:
    subprocess.run(["osascript", "-e", f'tell application "System Events" to {key}'], check=True)


def main() -> None:
    tabs, sofya, pace, *command = sys.argv[1:]
    # Short, since a socket's path can't be long.
    state = Path(tempfile.mkdtemp(prefix="sofya-", dir="/tmp"))
    environment = os.environ | {"SOFYA_STATE_DIR": str(state)}
    # The window that is measured has the terminal alone, with the grid that bench/run.sh asks for. On a Mac the first
    # window of somebody has a title bar, which takes two rows, so this one opens as after a window that had none.
    (state / "windows.json").write_text('{"last":{}}')
    first = [sofya, "--font-size", "10.5", "--pace", pace]
    # Those after the first go to the app that runs, and return at once. Their servers are children of
    # the app, by which measure.py finds them: those that `sofya new-session` starts are nobody's.
    shell = ["-e", os.environ["SHELL"]]
    if tabs == "split":
        asks = [[*first, *shell]]
    else:
        asks = [first] + [[sofya, *shell]] * (int(tabs) - 1)
        asks[-1] = [*(first if tabs == "1" else [sofya]), "-e", *command]
    app = subprocess.Popen(asks[0], env=environment)
    for number, ask in enumerate(asks[1:], start=1):
        while len(list(state.glob("panes/*.sock"))) < number:
            time.sleep(0.1)
        subprocess.run(ask, env=environment, check=True)
    if tabs == "split":
        split(sofya, state, environment, command)
    app.wait()
    for pane in state.glob("panes/*.json"):
        subprocess.run([sofya, "kill-window", "-t", f"%{pane.stem}"], env=environment, check=False)
    shutil.rmtree(state)


if __name__ == "__main__":
    main()
