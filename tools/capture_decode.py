# SPDX-License-Identifier: MIT OR Apache-2.0

from __future__ import annotations

import argparse
import json
import struct
import subprocess
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Iterable

import yaml

HEADER_SIZE = 32
HEADER = struct.Struct("<IHHI5I")
MAX_CONTAINER = 16 * 1024 * 1024

KIND_NAMES = {
    1: "command",
    2: "data",
    3: "response",
    4: "event",
}


@dataclass
class Transfer:
    ts: float
    endpoint: int
    data: bytes


@dataclass
class Decoded:
    seq: int
    ts: float
    direction: str
    endpoint: int
    kind: int
    kind_name: str
    opcode: str
    opcode_name: str
    txid: int
    params: list[int]
    data_hex: str
    data_len: int
    request_seq: int | None = None


class OpcodeBook:
    def __init__(self, data: dict[str, Any]):
        self.kinds = data.get("kinds", {})
        self.responses = data.get("response_codes", {})
        self.operations = data.get("operations", {})

    @classmethod
    def load(cls, path: Path) -> OpcodeBook:
        return cls(yaml.safe_load(path.read_text()) or {})

    def kind_name(self, kind: int) -> str:
        return self.kinds.get(f"0x{kind:04x}", KIND_NAMES.get(kind, "unknown"))

    def name(self, kind: int, opcode: int) -> str:
        key = f"0x{opcode:04x}"
        if kind == 3:
            return self.responses.get(key, "unknown")
        return self.operations.get(key, {}).get("name", "unknown")


def clean_hex(value: Any) -> str:
    if isinstance(value, list):
        return "".join(f"{int(item, 0) if isinstance(item, str) else int(item):02x}" for item in value)
    text = str(value)
    return text.replace(":", "").replace(" ", "").replace("-", "").lower()


def _find_field(node: Any, candidates: Iterable[str]) -> Any:
    if isinstance(node, dict):
        for key, value in node.items():
            if key in candidates and isinstance(value, (str, int)):
                return value
            found = _find_field(value, candidates)
            if found is not None:
                return found
    elif isinstance(node, list):
        for item in node:
            found = _find_field(item, candidates)
            if found is not None:
                return found
    return None


def transfers_from_capture(path: Path) -> list[Transfer]:
    process = subprocess.run(
        ["tshark", "-r", str(path), "-T", "json"],
        capture_output=True,
        text=True,
        check=True,
    )
    packets = json.loads(process.stdout)
    transfers = []
    for packet in packets:
        source = packet.get("_source", {})
        layers = source.get("layers", {})
        endpoint = _find_field(
            layers,
            ("usb.endpoint_address", "usb.endpoint", "usb.endpoint_address.number"),
        )
        payload = _find_field(
            layers,
            ("usb.capdata", "usb.data", "usbhid.data", "usb.data.data"),
        )
        if endpoint is None or payload is None:
            continue
        transfers.append(
            Transfer(
                ts=float(source.get("frame", {}).get("frame.time_epoch", 0) or 0),
                endpoint=int(str(endpoint), 0) & 0xFF,
                data=bytes.fromhex(clean_hex(payload)),
            )
        )
    return transfers


def transfers_from_fixture(path: Path) -> list[Transfer]:
    document = json.loads(path.read_text())
    transfers = []
    for item in document["transfers"]:
        endpoint = item["endpoint"]
        transfers.append(
            Transfer(
                ts=float(item.get("ts", 0)),
                endpoint=int(str(endpoint), 0) & 0xFF,
                data=bytes.fromhex(clean_hex(item["data"])),
            )
        )
    return transfers


class EndpointStream:
    def __init__(self, endpoint: int):
        self.endpoint = endpoint
        self.buffer = bytearray()
        self.ts = 0.0

    def feed(self, transfer: Transfer) -> None:
        if not self.ts:
            self.ts = transfer.ts
        self.buffer.extend(transfer.data)

    def next_container(self) -> bytes | None:
        if len(self.buffer) < 12:
            return None
        length = struct.unpack_from("<I", self.buffer)[0]
        if length < 12 or length > MAX_CONTAINER:
            raise ValueError(f"invalid PTP container length {length} on endpoint 0x{self.endpoint:02x}")
        if len(self.buffer) < length:
            return None
        container = bytes(self.buffer[:length])
        del self.buffer[:length]
        return container


def decode_transfers(transfers: Iterable[Transfer], book: OpcodeBook) -> list[Decoded]:
    streams: dict[int, EndpointStream] = {}
    containers: list[tuple[float, int, bytes]] = []
    for transfer in transfers:
        stream = streams.setdefault(transfer.endpoint, EndpointStream(transfer.endpoint))
        stream.feed(transfer)
        while (container := stream.next_container()) is not None:
            containers.append((stream.ts, transfer.endpoint, container))

    records = []
    request_by_txid: dict[int, int] = {}
    for seq, (ts, endpoint, container) in enumerate(containers, start=1):
        length, kind, opcode, txid = struct.unpack_from("<IHHI", container)
        # Wire framing: data containers use a bare 12-byte header; padded
        # containers (>= 32 bytes) carry five parameter slots; short
        # responses carry their parameters inline after the 12-byte header.
        if kind == 2:
            params = []
            data_start = 12
        elif length >= HEADER_SIZE:
            params = list(struct.unpack_from("<5I", container, 12))
            data_start = HEADER_SIZE
        else:
            count = min(5, (length - 12) // 4)
            params = list(struct.unpack_from(f"<{count}I", container, 12)) if count else []
            data_start = 12 + count * 4
        request_seq = None
        if kind == 1:
            request_by_txid[txid] = seq
        else:
            request_seq = request_by_txid.get(txid)
        records.append(
            Decoded(
                seq=seq,
                ts=ts,
                direction="in" if endpoint & 0x80 else "out",
                endpoint=endpoint,
                kind=kind,
                kind_name=book.kind_name(kind),
                opcode=f"0x{opcode:04x}",
                opcode_name=book.name(kind, opcode),
                txid=txid,
                params=list(params),
                data_hex=container[data_start:length].hex(),
                data_len=length - data_start,
                request_seq=request_seq,
            )
        )
    return records


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--capture", type=Path, help="pcapng/USBPcap capture to decode via tshark")
    source.add_argument("--fixture", type=Path, help="JSON list of synthetic USB transfers")
    parser.add_argument("--opcodes", type=Path, default=Path(__file__).with_name("opcodes.yaml"))
    parser.add_argument("--out", type=Path, help="output JSONL file (default: stdout)")
    args = parser.parse_args(argv)

    book = OpcodeBook.load(args.opcodes)
    transfers = (
        transfers_from_capture(args.capture)
        if args.capture
        else transfers_from_fixture(args.fixture)
    )
    records = decode_transfers(transfers, book)
    lines = "".join(json.dumps(asdict(record)) + "\n" for record in records)
    if args.out:
        args.out.write_text(lines)
    else:
        sys.stdout.write(lines)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
