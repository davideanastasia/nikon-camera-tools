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
