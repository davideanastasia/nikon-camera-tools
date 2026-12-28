# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import argparse
import hashlib
import json
import re
import struct
import sys
from pathlib import Path
from typing import Any

import yaml


def load_opcodes(path: Path) -> dict[str, int]:
    document = yaml.safe_load(path.read_text()) or {}
    return {
        str(entry.get("name", key)): int(key, 16)
        for key, entry in (document.get("operations") or {}).items()
    }


def find_all(haystack: bytes, needle: bytes, limit: int) -> list[int]:
    offsets = []
    start = 0
    while len(offsets) < limit:
        index = haystack.find(needle, start)
        if index < 0:
            break
        offsets.append(index)
        start = index + 1
    return offsets


def _plausible_entry(data: bytes, offset: int) -> bool:
    if offset < 0 or offset + 8 > len(data):
        return False
    opcode, zero, handler = struct.unpack_from(">HHI", data, offset)
    if zero != 0 or not (0x40000 <= handler < 0x800000):
        return False
    return (
        0x1000 <= opcode <= 0x1100
        or 0x9000 <= opcode <= 0x9900
        or 0xF000 <= opcode <= 0xFEFF
    )


def find_ptp_tables(data: bytes, min_entries: int = 8) -> list[dict[str, Any]]:
    """Locate stride-8 BE PTP operation tables: [id u16][zero u16][handler VA u32].

    Anchored on ENTER_SERVICE (0xFC01) entries; walks both directions while
    entries stay plausible. Returns tables with at least `min_entries`.
    """
    tables = []
    seen_starts = set()
    anchor = struct.pack(">H", 0xFC01)
    start = 0
    while True:
        index = data.find(anchor, start)
        if index < 0:
            break
        start = index + 1
        if not _plausible_entry(data, index):
            continue
        table_start = index
        while _plausible_entry(data, table_start - 8):
            table_start -= 8
        if table_start in seen_starts:
            continue
        seen_starts.add(table_start)
        entries = []
        offset = table_start
        while _plausible_entry(data, offset):
            opcode, _zero, handler = struct.unpack_from(">HHI", data, offset)
            entries.append({"id": f"0x{opcode:04x}", "handler": f"0x{handler:x}"})
            offset += 8
        if len(entries) >= min_entries:
            tables.append(
                {
                    "offset": f"0x{table_start:x}",
                    "entry_count": len(entries),
                    "entries": entries,
                }
            )
    return tables


def scan(path: Path, opcodes: dict[str, int], limit: int = 5) -> dict[str, Any]:
    data = path.read_bytes()
    header = data[:256].decode("ascii", errors="ignore")
    versions = [
        match.group(0).strip()
        for match in re.finditer(r"PVer\.[0-9][^\x00]{0,80}", data.decode("ascii", errors="ignore"))
    ][:8]
    opcode_offsets = {}
    for name, opcode in sorted(opcodes.items(), key=lambda item: item[1]):
        candidates = set()
        candidates.update(find_all(data, struct.pack("<I", opcode), limit))
        candidates.update(find_all(data, struct.pack("<I", opcode)[::-1], limit))
        candidates.update(find_all(data, struct.pack("<H", opcode), limit))
        candidates.update(find_all(data, struct.pack(">H", opcode), limit))
        opcode_offsets[name] = [f"0x{offset:x}" for offset in sorted(candidates)[:limit]]
    return {
        "file": str(path),
        "sha256": hashlib.sha256(data).hexdigest(),
        "size": len(data),
        "header": header.strip("\x00 "),
        "model_candidates": sorted(set(re.findall(r"\bD[0-9]{2,3}[A-Z]?\b", header))),
        "version_strings": versions,
        "opcode_offsets": opcode_offsets,
        "ptp_tables": find_ptp_tables(data),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--firmware", type=Path, required=True)
    parser.add_argument("--opcodes", type=Path, default=Path(__file__).with_name("opcodes.yaml"))
    parser.add_argument("--limit", type=int, default=5)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args(argv)

    report = scan(args.firmware, load_opcodes(args.opcodes), args.limit)
    text = json.dumps(report, indent=2) + "\n"
    if args.out:
        args.out.write_text(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
