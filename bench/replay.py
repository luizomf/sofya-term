"""Play recorded terminal output frame by frame and time how the terminal keeps up.

    python3 bench/replay.py record FILE SECONDS PROGRAM [ARGUMENTS ...]   in a 47x142 PTY of its own
    python3 bench/replay.py play FILE RESULT                              inside the terminal under test

A frame is what sits between the marks of synchronized output (mode 2026). Each is written
on schedule, 30 a second, followed by a question every terminal answers (where is the
cursor?). The answer comes once the terminal has read and parsed the whole frame. So this
sees a slow parser or a busy main loop, and not a frame that was parsed and never drawn.
"""

import fcntl
import json
import os
import pty
import select
import struct
import sys
import termios
import time
import tty
from pathlib import Path

ROWS, COLS = 47, 142
END = b"\x1b[?2026l"
TICK = 1 / 30


def record(file: str, seconds: str, *program: str) -> None:
    pid, fd = pty.fork()
    if pid == 0:
        time.sleep(0.3)  # for the size below
        os.execvp(program[0], program)  # noqa: S606 - the program is the point
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
    end = time.monotonic() + float(seconds)
    with Path(file).open("wb") as out:
        while time.monotonic() < end:
            out.write(os.read(fd, 65536))
    os.close(fd)
    os.waitpid(pid, 0)


def play(file: str, result: str) -> None:
    frames = [frame + END for frame in Path(file).read_bytes().split(END)[:-1]]
    size = os.get_terminal_size()
    before = termios.tcgetattr(0)
    tty.setraw(0)
    answers, late = [], 0
    try:
        due = time.monotonic()
        for frame in frames:
            begun = time.monotonic()
            late += begun - due > TICK / 2
            view = memoryview(frame + b"\x1b[6n")
            while view:
                view = view[os.write(1, view) :]
            answer = b""
            while not answer.endswith(b"R") and select.select([0], [], [], 2)[0]:
                answer += os.read(0, 1024)
            answers.append(1000 * (time.monotonic() - begun))
            due = max(due + TICK, time.monotonic())
            time.sleep(due - time.monotonic() if due > time.monotonic() else 0)
    finally:
        termios.tcsetattr(0, termios.TCSANOW, before)
    answers.sort()

    def at(share: float) -> float:
        return round(answers[min(int(share * len(answers)), len(answers) - 1)], 1)

    summary = {
        "grid": f"{size.lines}x{size.columns}",
        "frames": len(frames),
        "kb_per_frame": round(sum(map(len, frames)) / len(frames) / 1024, 1),
        "answer_ms": {"median": at(0.5), "p99": at(0.99), "max": at(1)},
        "late_frames": late,
    }
    with Path(result).open("a") as out:
        out.write(json.dumps(summary) + "\n")


if __name__ == "__main__":
    {"record": record, "play": play}[sys.argv[1]](*sys.argv[2:])
