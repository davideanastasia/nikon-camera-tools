# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("jsonl", type=Path, nargs="?", help="decoded JSONL (default: stdin)")
    args = parser.parse_args(argv)

    lines = args.jsonl.read_text().splitlines() if args.jsonl else sys.stdin.read().splitlines()
    for line in lines:
        record = json.loads(line)
        link = f" -> #{record['request_seq']}" if record.get("request_seq") else ""
        print(
            f"{record['seq']:3d} {record['ts']:10.6f} "
            f"{record['direction'].upper():3} EP {record['endpoint']:02x} "
            f"{record['kind_name']:<8} {record['opcode_name']:<24} "
            f"txid={record['txid']} params={record['params']} "
            f"data={record['data_len']}{link}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
