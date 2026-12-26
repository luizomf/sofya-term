"""Run termbench's scenes in this terminal and keep its numbers instead of printing them.

python3 bench/scenes.py TERMBENCH RESULT [ARGUMENTS OF TERMBENCH ...]
"""

import json
import sys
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

    def report(results: list, *, rtt_used: bool, stalled: list[str], **_: object) -> None:
        rows = [asdict(row) if is_dataclass(row) else row._asdict() for row in results]
        numbers = ("fps", "p50_ms", "p95_ms", "max_ms")
        kept = {row["scene"]: {key: round(row[key], 2) for key in numbers} for row in rows}
        # Without answers it measures writing, not drawing, and a scene that stalled is cut short.
        Path(result).write_text(json.dumps(kept | {"answered": rtt_used, "stalled": stalled}))

    vars(termbench)["report"] = report
    sys.argv = ["termbench", *arguments]
    termbench.main()


if __name__ == "__main__":
    main()
