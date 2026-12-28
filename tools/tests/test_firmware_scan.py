# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from firmware_scan import scan  # noqa: E402

OPCODES = {"ENTER_SERVICE": 0xFC01, "READ_MEM_BLOCK": 0xFE31}


def test_scan_extracts_identification(tmp_path: Path) -> None:
    data = (
        b"D90  Firmware A Copyright Nikon Corp.\x00"
        + b"PVer.1.01a D90 2014/07/18 This version is not tested\x00"
        + struct.pack("<I", 0xFC01)
        + b"\x00" * 8
    )
    path = tmp_path / "firmware.bin"
    path.write_bytes(data)
    report = scan(path, OPCODES)
    assert "D90" in report["model_candidates"]
    assert any("PVer.1.01a" in value for value in report["version_strings"])
    assert report["opcode_offsets"]["ENTER_SERVICE"] == [
        f"0x{len(data) - 12:x}"
    ]
    assert report["sha256"] == report["sha256"].lower()


def _entry(opcode: int, handler: int) -> bytes:
    return struct.pack(">HHI", opcode, 0, handler)


def test_find_ptp_table(tmp_path: Path) -> None:
    ids = [0xFC01, 0xFC02, 0xFE01, 0xFE02, 0xFD31, 0xFE31, 0xFC31, 0xFEB1, 0xFDB2, 0xFEB2]
    table = b"".join(_entry(opcode, 0x100000 + i * 0x100) for i, opcode in enumerate(ids))
    data = b"\x00" * 64 + table + b"\x00" * 64
    path = tmp_path / "firmware.bin"
    path.write_bytes(data)
    report = scan(path, OPCODES)
    assert len(report["ptp_tables"]) == 1
    found = report["ptp_tables"][0]
    assert found["offset"] == "0x40"
    assert found["entry_count"] == len(ids)
    assert found["entries"][0] == {"id": "0xfc01", "handler": "0x100000"}
    assert found["entries"][5]["id"] == "0xfe31"


def test_no_table_in_random_data(tmp_path: Path) -> None:
    path = tmp_path / "firmware.bin"
    path.write_bytes(bytes(range(256)) * 4)
    report = scan(path, OPCODES)
    assert report["ptp_tables"] == []
