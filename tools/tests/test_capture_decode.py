# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from capture_decode import (  # noqa: E402
    HEADER,
    HEADER_SIZE,
    OpcodeBook,
    decode_transfers,
    main,
    transfers_from_fixture,
)

OPCODES = OpcodeBook.load(Path(__file__).resolve().parents[1] / "opcodes.yaml")


def container(kind: int, opcode: int, txid: int, params: tuple[int, ...] = (), data: bytes = b"") -> bytes:
    padded = params + (0,) * (5 - len(params))
    return struct.pack("<IHHI5I", HEADER_SIZE + len(data), kind, opcode, txid, *padded) + data


def fixture(tmp_path: Path, transfers: list[tuple[float, int, bytes]]) -> Path:
    path = tmp_path / "capture.json"
    path.write_text(
        json.dumps(
            {
                "transfers": [
                    {"ts": ts, "endpoint": endpoint, "data": data.hex()}
                    for ts, endpoint, data in transfers
                ]
            }
        )
    )
    return path


def test_decode_full_session(tmp_path: Path) -> None:
    path = fixture(
        tmp_path,
        [
            (0.1, 0x01, container(1, 0xFC01, 1)),
            (0.2, 0x01, container(1, 0xFE34, 2, (0x1000, 0x40))),
            (0.3, 0x81, container(3, 0x2001, 1)),
            (0.4, 0x81, container(3, 0x2001, 2, data=b"\x01\x02\x03\x04")),
        ],
    )
    records = decode_transfers(transfers_from_fixture(path), OPCODES)
    assert [record.opcode_name for record in records] == [
        "ENTER_SERVICE",
        "READ_MEM_DIRECT",
        "OK",
        "OK",
    ]
    assert [record.direction for record in records] == ["out", "out", "in", "in"]
    assert records[1].params[:2] == [0x1000, 0x40]
    assert records[2].request_seq == 1
    assert records[3].request_seq == 2
    assert records[3].data_hex == "01020304"
    assert records[3].data_len == 4


def test_partial_container_reassembly(tmp_path: Path) -> None:
    blob = container(3, 0x2001, 7, data=b"abcdef")
    chunks = [(0.5 + index / 100, 0x81, blob[index : index + 10]) for index in range(0, len(blob), 10)]
    records = decode_transfers(transfers_from_fixture(fixture(tmp_path, chunks)), OPCODES)
    assert len(records) == 1
    assert records[0].data_hex == b"abcdef".hex()
    assert records[0].txid == 7


def test_invalid_length_is_rejected(tmp_path: Path) -> None:
    bad = struct.pack("<IHHI5I", 8, 1, 0xFC01, 1, 0, 0, 0, 0, 0)
    path = fixture(tmp_path, [(0.0, 0x01, bad)])
    try:
        decode_transfers(transfers_from_fixture(path), OPCODES)
    except ValueError as error:
        assert "invalid PTP container length 8" in str(error)
    else:
        raise AssertionError("expected ValueError")


def test_short_response_container(tmp_path: Path) -> None:
    raw = struct.pack("<IHHI", 12, 3, 0x2005, 1)
    path = fixture(tmp_path, [(0.0, 0x81, raw)])
    records = decode_transfers(transfers_from_fixture(path), OPCODES)
    assert len(records) == 1
    assert records[0].opcode_name == "OperationNotSupported"
    assert records[0].data_len == 0
    assert records[0].params == []


def test_cli_writes_jsonl(tmp_path: Path) -> None:
    path = fixture(tmp_path, [(0.0, 0x01, container(1, 0xFC01, 1))])
    out = tmp_path / "decoded.jsonl"
    assert main(["--fixture", str(path), "--out", str(out)]) == 0
    record = json.loads(out.read_text().splitlines()[0])
    assert record["opcode_name"] == "ENTER_SERVICE"
    assert record["request_seq"] is None
