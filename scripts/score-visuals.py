#!/usr/bin/env python3
"""Deterministic per-image pixel similarity proxy; not a Visual Ralph substitute."""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

from PIL import Image, ImageChops


STATES = {
    "01-model-key": "codexhero-v3-01-select-model-key.png",
    "02-connect-progress": "codexhero-v3-02-connect-progress.png",
    "03-connect-success": "codexhero-v3-03-connect-success.png",
    "04-connected-model-management": "codexhero-v3-04-connected-model-management.png",
    "04b-pending-pro": "codexhero-v3-04b-pending-pro.png",
    "06-restore-confirm": "codexhero-v3-06-restore-protected-confirm.png",
    "07-restore-progress": "codexhero-v3-07-restore-progress.png",
    "08-restore-success": "codexhero-v3-08-restore-success-one-click.png",
    "10-connection-status": "codexhero-v3-10-connection-status.png",
}


def similarity(reference: Path, current: Path) -> float:
    with Image.open(reference).convert("RGB") as ref, Image.open(current).convert("RGB") as cur:
        if cur.size != ref.size:
            cur = cur.resize(ref.size, Image.Resampling.LANCZOS)
        histogram = ImageChops.difference(ref, cur).histogram()
        squares = sum((value % 256) ** 2 * count for value, count in enumerate(histogram))
        rms = math.sqrt(squares / (ref.width * ref.height * 3))
        return max(0.0, 100.0 * (1.0 - rms / 255.0))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference", type=Path, default=Path("tests/visual/reference"))
    parser.add_argument("--current", type=Path, default=Path("test-results/visual/current"))
    parser.add_argument("--threshold", type=float, default=90.0)
    parser.add_argument("--report", type=Path, default=Path("test-results/visual/scores.json"))
    args = parser.parse_args()

    results = []
    failed = False
    for state, reference_name in STATES.items():
        reference = args.reference / reference_name
        current = args.current / f"{state}.png"
        if not reference.is_file() or not current.is_file():
            results.append({"state": state, "status": "missing", "reference": str(reference), "current": str(current)})
            failed = True
            continue
        score = round(similarity(reference, current), 2)
        status = "pass" if score >= args.threshold else "fail"
        results.append({"state": state, "status": status, "score": score})
        failed |= status == "fail"

    report = {
        "method": "normalized_rgb_rms_proxy",
        "visual_ralph": "see docs/testing/visual-ralph-verdict.json",
        "threshold": args.threshold,
        "results": results,
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
