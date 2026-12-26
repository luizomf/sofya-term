"""Run termbench's scenes in this terminal and keep its numbers instead of printing them.

python3 bench/scenes.py TERMBENCH RESULT [ARGUMENTS OF TERMBENCH ...]
"""

import json
import sys
from dataclasses import asdict, is_dataclass
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
from pathlib import Path


def main() -> None:
    path, result, *arguments = sys.argv[1:]
    loader = SourceFileLoader("termbench", path)
    spec = spec_from_loader("termbench", loader)
    termbench = module_from_spec(spec)
    sys.modules["termbench"] = termbench
    loader.exec_module(termbench)

    def report(results: list, **_: object) -> None:
        rows = [asdict(row) if is_dataclass(row) else row._asdict() for row in results]
        kept = {row["scene"]: {key: round(row[key], 2) for key in ("fps", "p50_ms", "p95_ms", "max_ms")} for row in rows}
        Path(result).write_text(json.dumps(kept))

    termbench.report = report
    sys.argv = ["termbench", *arguments]
    termbench.main()


if __name__ == "__main__":
    main()
