"""Give a program for the Mac the UUID of another one: python3 tools/uuid.py FROM TO. Sign it after that.

The linker puts one in each program (LC_UUID), by which macOS tells programs apart on the local network. See one-app.sh.
This runs on the Python 3.9 of Xcode's command line tools too.
"""

import struct
import sys
from pathlib import Path

HEADER = 32
LC_UUID = 0x1B


def place(program: bytes) -> slice:
    """Where the 16 bytes are, in a program for one processor of 64 bits."""
    magic, commands = struct.unpack_from("<I12xI", program)
    if magic != 0xFEEDFACF:  # noqa: PLR2004
        sys.exit("uuid.py: not a program for one processor of 64 bits")
    at = HEADER
    for _ in range(commands):
        kind, size = struct.unpack_from("<II", program, at)
        if kind == LC_UUID:
            return slice(at + 8, at + 24)
        at += size
    sys.exit("uuid.py: a program without a UUID")


source, target = (Path(name) for name in sys.argv[1:])
one, other = source.read_bytes(), target.read_bytes()
at = place(other)
target.write_bytes(other[: at.start] + one[place(one)] + other[at.stop :])
