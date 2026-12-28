# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path


def diff_runs(left: bytes, right: bytes) -> list[dict[str, int]]:
    if len(left) != len(right):
        raise ValueError(f"length mismatch: {len(left)} vs {len(right)}")
    runs = []
    start = None
    for index, (a, b) in enumerate(zip(left, right)):
        if a != b and start is None:
            start = index
        elif a == b and start is not None:
            runs.append({"offset": start, "length": index - start})
            start = None
    if start is not None:
        runs.append({"offset": start, "length": len(left) - start})
    return runs


def hexdump(data: bytes, base: int, width: int = 16) -> str:
    lines = []
    for offset in range(0, len(data), width):
        chunk = data[offset : offset + width]
        hex_part = " ".join(f"{byte:02x}" for byte in chunk)
        text = "".join(chr(byte) if 32 <= byte < 127 else "." for byte in chunk)
        lines.append(f"{base + offset:08x}  {hex_part:<{width * 3}}  {text}")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("left", type=Path)
    parser.add_argument("right", type=Path)
    parser.add_argument("--context", type=int, default=16, help="bytes of context around each run")
    parser.add_argument("--base", type=lambda value: int(value, 0), default=0, help="base address for display")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args(argv)

    left = args.left.read_bytes()
    right = args.right.read_bytes()
    runs = diff_runs(left, right)
    report = {
        "left": str(args.left),
        "right": str(args.right),
        "size": len(left),
        "differing_bytes": sum(run["length"] for run in runs),
        "runs": runs,
    }
    text_lines = [
        f"{args.left} vs {args.right}: {report['differing_bytes']}/{len(left)} bytes differ "
        f"in {len(runs)} run(s)"
    ]
    for run in runs:
        start = max(0, run["offset"] - args.context)
        end = min(len(left), run["offset"] + run["length"] + args.context)
        text_lines.append(
            f"--- run at {args.base + run['offset']:#x} length {run['length']} "
            f"(context {start:#x}..{end:#x})"
        )
        text_lines.append("left:")
        text_lines.append(hexdump(left[start:end], args.base + start))
        text_lines.append("right:")
        text_lines.append(hexdump(right[start:end], args.base + start))
    text = "\n".join(text_lines) + "\n"
    if args.out:
        args.out.write_text(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
