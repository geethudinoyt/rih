#!/usr/bin/env python3
"""Check the mixed-dashboard bench against its checked-in ms/frame baseline."""

import argparse
import math
import os
import re
import sys
from pathlib import Path

RESULT = re.compile(
    r"^mixed_dashboard: frames=(\d+) total_ms=([0-9.]+) "
    r"ms_per_frame=([0-9.]+)$",
    re.MULTILINE,
)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--baseline", required=True, type=Path)
    args = parser.parse_args()

    try:
        baseline = float(args.baseline.read_text(encoding="utf-8").strip())
        log = args.log.read_text(encoding="utf-8")
    except (OSError, ValueError) as error:
        print(f"benchmark check: {error}", file=sys.stderr)
        return 2

    matches = RESULT.findall(log)
    if len(matches) != 1:
        print(
            "benchmark check: expected one mixed_dashboard result line",
            file=sys.stderr,
        )
        return 2

    frames, _, measured_text = matches[0]
    measured = float(measured_text)
    if not math.isfinite(baseline) or baseline <= 0:
        print("benchmark check: baseline must be finite and positive", file=sys.stderr)
        return 2
    if not math.isfinite(measured) or measured < 0:
        print("benchmark check: measured frame time must be finite", file=sys.stderr)
        return 2

    limit = baseline * 1.20
    passed = measured <= limit
    result = "PASS" if passed else "FAIL"
    summary = (
        "## Mixed dashboard renderer benchmark\n\n"
        "| Result | Frames | Measured ms/frame | Baseline ms/frame | 120% limit ms/frame |\n"
        "| --- | ---: | ---: | ---: | ---: |\n"
        f"| {result} | {frames} | {measured:.3f} | {baseline:.3f} | {limit:.3f} |\n\n"
        "Regression threshold: fail only when measured frame time exceeds "
        "baseline by more than 20%.\n"
    )
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with Path(summary_path).open("a", encoding="utf-8") as stream:
            stream.write(summary)
    print(summary, end="")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
