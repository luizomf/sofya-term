"""Run termbench's scenes in this terminal and keep its numbers instead of printing them.

It writes a frame, asks where the cursor is, and waits for the answer. That times how fast the
terminal reads, and not what it draws: hence `parsed_fps`, and when each scene began and ended, for
measure.py to count what was drawn meanwhile.

python3 bench/scenes.py TERMBENCH RESULT [ARGUMENTS OF TERMBENCH ...]
"""

import json
import sys
import time
from dataclasses import asdict, is_dataclass
from importlib.machinery import SourceFileLoader
from pathlib import Path
from types import ModuleType


def main() -> None:
    path, result, *arguments = sys.argv[1:]
    loader = SourceFileLoader("termbench", path)
    termbench = ModuleType("termbench")
    termbench.__file__ = path
    sys.modules["termbench"] = termbench
    loader.exec_module(termbench)

    scene, write_all = termbench.run_scene, termbench.write_all
    during = {}
    written: list[float] = []

    def write(fd: int, data: bytes) -> None:
        written.append(time.time())
        write_all(fd, data)

    def run_scene(name: str, *arguments: object, **options: object) -> object:
        written.clear()  # it makes its frames first, which can take a second
        try:
            return scene(name, *arguments, **options)
        finally:
            during[name] = [written[0], written[-1]]

    def report(results: list, *, rtt_used: bool, stalled: list[str], **_: object) -> None:
        rows = [asdict(row) if is_dataclass(row) else row._asdict() for row in results]
        numbers = {"parsed_fps": "fps", "p50_ms": "p50_ms", "p95_ms": "p95_ms", "max_ms": "max_ms"}
        kept = {
            row["scene"]: {key: round(row[its], 2) for key, its in numbers.items()} | {"during": during[row["scene"]]}
            for row in rows
        }
        # Without answers it measures writing, not drawing, and a scene that stalled is cut short.
        Path(result).write_text(json.dumps(kept | {"answered": rtt_used, "stalled": stalled}))

    vars(termbench).update(report=report, run_scene=run_scene, write_all=write)
    sys.argv = ["termbench", *arguments]
    termbench.main()


if __name__ == "__main__":
    main()
