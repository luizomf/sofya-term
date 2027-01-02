"""A window of the real Sofya with nobody's screen, and somebody in front of it: `sofya attach` in a terminal."""

from __future__ import annotations

import fcntl
import os
import pty
import signal
import struct
import subprocess
import termios
import threading
import time
from pathlib import Path
from typing import TYPE_CHECKING, NoReturn

if TYPE_CHECKING:
    from collections.abc import Callable

HOME = Path.home()
ROWS, COLUMNS = 40, 120
# Between two looks at how the window is.
LOOK = 0.05
# How long a sign has to stay before it counts as what Sofya shows, and how long to wait for that.
STAYS = 1.5
PATIENCE = 30.0


# How a step truly was when its agent didn't do what the round needs of it.
UNTRIED = "couldn't be tried"


class DriveError(Exception):
    """The agent didn't do what the round needs of it, so nothing can be said of Sofya's sign."""


def cant(why: str) -> NoReturn:
    raise DriveError(why)


def sofya(*arguments: str) -> str:
    done = subprocess.run(["sofya", *arguments], capture_output=True, text=True, cwd=HOME, check=False)
    return (done.stdout + done.stderr).rstrip()


def until(is_so: Callable[[], object], patience: float = PATIENCE) -> bool:
    end = time.monotonic() + patience
    while time.monotonic() < end:
        if is_so():
            return True
        time.sleep(LOOK)
    return False


class Window:
    def __init__(self, name: str, folder: Path) -> None:
        self.name = name
        folder.mkdir(parents=True, exist_ok=True)
        made = subprocess.run(
            ["sofya", "new-session", "-dP", "-s", name, "-F", "#{pane_id}"],
            capture_output=True,
            text=True,
            cwd=folder,
            check=True,
        )
        self.id = made.stdout.strip()
        # Each sign that Sofya showed, and when.
        self.signs: list[tuple[float, str]] = []
        self.began = time.monotonic()
        self.person = Person(name)
        threading.Thread(target=self.watch, daemon=True).start()

    def sign(self) -> str:
        """How Sofya says that it is, without what the agent itself says of why."""
        words = sofya("display", "-p", "-t", self.id, "#{pane_status}").split()
        return " ".join(words[:2] if words[:1] == ["blocked"] else words[:1])

    def words(self) -> str:
        """What follows the sign: the agent's own words for what it does."""
        status = sofya("display", "-p", "-t", self.id, "#{pane_status}").split()
        return " ".join(status[2:] if status[:1] == ["blocked"] else status[1:])

    def watch(self) -> None:
        while True:
            sign = self.sign()
            if not self.signs or self.signs[-1][1] != sign:
                self.signs.append((time.monotonic() - self.began, sign))
            time.sleep(LOOK)

    def shown(self, after: str | None = None, patience: float = PATIENCE) -> str:
        """The sign once it has stayed. With `after`, it first gets the time to be another than that one."""
        if after is not None:
            until(lambda: self.sign() != after, patience / 2)
        end = time.monotonic() + patience
        sign, since = self.sign(), time.monotonic()
        while time.monotonic() < end and time.monotonic() - since < STAYS:
            time.sleep(LOOK)
            now = self.sign()
            if now != sign:
                sign, since = now, time.monotonic()
        return sign

    def screen(self) -> str:
        lines = sofya("capture-pane", "-p", "-t", self.id).splitlines()
        return "\n".join(line.rstrip() for line in lines if line.strip())

    def is_quiet(self, long: float) -> bool:
        """Whether whoever looks at it has seen nothing new for this many seconds."""
        return time.monotonic() - self.person.drawn >= long

    def programs(self) -> list[str]:
        """What runs in it besides its shell."""
        tty = sofya("display", "-p", "-t", self.id, "#{pane_tty}").removeprefix("/dev/")
        listed = subprocess.run(["ps", "-t", tty, "-o", "comm="], capture_output=True, text=True, check=False)
        return listed.stdout.split()[1:]

    def lose_its_shell(self) -> None:
        """Kills the server that keeps its shell, as when the machine goes down, and comes back to it."""
        shell = sofya("display", "-p", "-t", self.id, "#{pane_pid}")
        server = subprocess.run(["ps", "-o", "ppid=", "-p", shell], capture_output=True, text=True, check=True)
        self.person.leave()
        os.kill(int(server.stdout), signal.SIGKILL)
        time.sleep(0.5)
        self.person = Person(self.name)


class Person:
    def __init__(self, session: str) -> None:
        self.pid, self.terminal = pty.fork()
        if self.pid == 0:
            os.chdir(HOME)
            os.execvp("sofya", ["sofya", "attach", "-t", session])  # noqa: S606, with no shell between
        fcntl.ioctl(self.terminal, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        # When something was last drawn for this person.
        self.drawn = time.monotonic()
        threading.Thread(target=self.read, daemon=True).start()
        time.sleep(0.5)

    def read(self) -> None:
        try:
            while os.read(self.terminal, 65536):
                self.drawn = time.monotonic()
        except OSError:
            pass

    def press(self, keys: str) -> None:
        os.write(self.terminal, keys.encode())

    def say(self, text: str) -> None:
        """Types it as a hand does, and sends it."""
        for letter in text:
            self.press(letter)
            time.sleep(0.01)
        time.sleep(0.4)
        self.press("\r")

    def leave(self) -> None:
        os.kill(self.pid, signal.SIGHUP)
        os.waitpid(self.pid, 0)
        os.close(self.terminal)
