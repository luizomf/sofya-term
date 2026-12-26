"""Ask the terminal where the cursor ends after each of these, and save the answers.

    python3 bench/widths.py FILE [TEXT ...]

Run it in two terminals and `diff` the files.
"""

import os
import sys
import termios
import tty
from pathlib import Path

TEXTS = """
⬛️ ⬛ ☀️ ☀ 🎈 🪊 🥁 🐶 🍎 🚗 🌙 👩‍🚀 📷 🔵 ⚙️ ⚙ 🎉 🏠 🌱 🌎 👋 👋🏽 👨‍👩‍👧 🇧🇷 ❤️ ❤ 1️⃣ ⏺ ⏺️ ⏸ ✔ ✔️ ⚠ ⚠️ ℹ ✳ ✻ ⎿
á ã ç 日 한 ｱ … — → ─ █ ⣿
"""  # noqa: RUF001 - the sign is the question
WHOLE = ["\uf09b", "\ue0b0", "\U000f0954", "❤️☀️🎈🎈🪊🥁🐶🍎🚗🌙🚗👩‍🚀📷🔵👩‍🚀🚗⚙️🚗🎉🏠🌱🌎"]


def column() -> int:
    os.write(1, b"\x1b[6n")
    answer = b""
    while not answer.endswith(b"R"):
        answer += os.read(0, 32)
    return int(answer.rpartition(b";")[2].removesuffix(b"R"))


def main() -> None:
    output, *texts = sys.argv[1:]
    before = termios.tcgetattr(0)
    tty.setcbreak(0)
    lines = []
    try:
        for text in texts or [*TEXTS.split(), *WHOLE]:
            os.write(1, b"\r\x1b[K" + text.encode())
            codes = " ".join(f"{ord(character):x}" for character in text)
            lines.append(f"{column() - 1} {text} {codes}\n")
    finally:
        termios.tcsetattr(0, termios.TCSANOW, before)
    Path(output).write_text("".join(lines))


if __name__ == "__main__":
    main()
