# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import argparse
import binascii
import functools
import json
import struct
import sys
from pathlib import Path


def crc16(data: bytes, poly: int, init: int, reflect: bool, xorout: int) -> int:
    crc = init
    for byte in data:
        if reflect:
            crc ^= byte
            for _ in range(8):
                crc = (crc >> 1) ^ poly if crc & 1 else crc >> 1
        else:
            crc ^= byte << 8
            for _ in range(8):
                crc = ((crc << 1) ^ poly) & 0xFFFF if crc & 0x8000 else (crc << 1) & 0xFFFF
    return (crc ^ xorout) & 0xFFFF


ALGORITHMS = {
    "sum8": (1, lambda data: sum(data) & 0xFF),
    "xor8": (1, lambda data: functools.reduce(int.__xor__, data, 0)),
    "sum16_le": (2, lambda data: sum(struct.unpack(f"<{len(data) // 2}H", data[: len(data) // 2 * 2])) & 0xFFFF),
    "crc16_ccitt_false": (2, lambda data: crc16(data, 0x1021, 0xFFFF, False, 0)),
    "crc16_xmodem": (2, lambda data: crc16(data, 0x1021, 0, False, 0)),
    "crc16_arc": (2, lambda data: crc16(data, 0xA001, 0, True, 0)),
    "crc16_modbus": (2, lambda data: crc16(data, 0xA001, 0xFFFF, True, 0)),
    "crc32": (4, lambda data: binascii.crc32(data) & 0xFFFFFFFF),
}


def probe(block: bytes) -> list[dict[str, object]]:
    matches = []
    for name, (size, compute) in ALGORITHMS.items():
        if len(block) <= size:
            continue
        body, trailer = block[:-size], block[-size:]
        value = int(compute(body))
        for endian in ("little", "big"):
            if int.from_bytes(trailer, endian) == value:
                matches.append(
                    {
                        "algorithm": name,
                        "trailer_size": size,
                        "endian": endian,
                        "trailer_offset": len(block) - size,
                        "value": value.to_bytes(size, endian).hex(),
                    }
                )
    return matches


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("block", type=Path)
    parser.add_argument("--offset", type=lambda value: int(value, 0), default=0)
    parser.add_argument("--length", type=lambda value: int(value, 0))
    parser.add_argument("--out", type=Path)
    args = parser.parse_args(argv)

    data = args.block.read_bytes()
    block = data[args.offset :] if args.length is None else data[args.offset : args.offset + args.length]
    report = {"file": str(args.block), "offset": args.offset, "length": len(block), "matches": probe(block)}
    text = json.dumps(report, indent=2) + "\n"
    if args.out:
        args.out.write_text(text)
    else:
        sys.stdout.write(text)
    return 1 if report["matches"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
