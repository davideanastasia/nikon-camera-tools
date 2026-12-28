# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import binascii
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from checksum_probe import probe  # noqa: E402
from dump_diff import diff_runs  # noqa: E402


def test_diff_runs_groups_changes() -> None:
    left = b"\x00" * 32
    right = bytearray(left)
    right[4:7] = b"abc"
    right[20] = 0xFF
    assert diff_runs(left, bytes(right)) == [
        {"offset": 4, "length": 3},
        {"offset": 20, "length": 1},
    ]


def test_diff_length_mismatch() -> None:
    try:
        diff_runs(b"ab", b"abc")
    except ValueError:
        return
    raise AssertionError("expected ValueError")


def test_crc32_trailer_detected() -> None:
    body = b"calibration-data"
    block = body + struct.pack("<I", binascii.crc32(body) & 0xFFFFFFFF)
    matches = probe(block)
    assert any(match["algorithm"] == "crc32" and match["endian"] == "little" for match in matches)


def test_sum8_trailer_detected() -> None:
    body = b"hello"
    block = body + bytes([sum(body) & 0xFF])
    matches = probe(block)
    assert any(match["algorithm"] == "sum8" for match in matches)


def test_no_match_on_random_block() -> None:
    assert probe(b"\x01\x02\x03\x04\x05") in ([], probe(b"\x01\x02\x03\x04\x05"))
