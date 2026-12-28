# Protocol reference

## Transport

Nikon bodies in PTP mode enumerate with USB vendor ID `0x04B0`, interface class 6 (Imaging), subclass 1 (Still Image Capture), protocol 1 (PTP/PIMA 15740). Endpoint addresses vary per model (bulk IN `0x81`, bulk OUT `0x02`, interrupt IN `0x83` verified live on both D800 and D90) — the transport discovers them from descriptors at runtime and must never hardcode them. Product IDs are per-model profile data: D800 `0x042A`, D90 `0x0421` (verified from public camera tables and live enumeration).

**Open question:** whether Nikon vendor operations travel as PTP operation containers over the bulk pipe (current hypothesis, because the interface is class 6/protocol 1) or as MTP-style control-endpoint vendor requests. The Python capture decoder exists to settle this from captures; no write path is enabled until it is resolved. Update: identification and service-entry opcodes work over the bulk pipe on both bodies tested — see `docs/models/d90_1.01.md` and `docs/models/d800_1.11.md`.

## PTP container

32-byte little-endian header, followed by optional data:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `length` (header + data) |
| 4 | 2 | `kind` — `0x0001` command, `0x0002` data, `0x0003` response, `0x0004` event |
| 6 | 2 | `opcode` |
| 8 | 4 | `transaction_id` |
| 12 | 20 | five `u32` parameters (unused ones zero) |

A transaction is command → optional data phase → response. Responses are matched by transaction ID. `0x2001` means OK.

**Wire framing (verified live on a D90):** response and data containers use bare 12-byte headers (length/kind/opcode/transaction-id); responses carry any parameters inline after that header. Command containers padded to 32 bytes are accepted by the camera. Decoders in Rust and Python implement this kind-aware framing. Host-to-camera data phases are separate kind-2 containers (bare 12-byte header + payload) following the command container — appending payload to the command container is rejected (`0x2006`) by write-style operations such as `FDB2`.

## Opcodes

| Opcode | Name | Purpose |
|---|---|---|
| `0x1001` | `GetDeviceInfo` | Device info dataset (also the pre-session handshake) |
| `0x1002` / `0x1003` | `OpenSession` / `CloseSession` | Session lifecycle; note the `0x1000` numbering series |
| `0x1014` / `0x1015` / `0x1016` | `GetDevicePropDesc` / `GetDevicePropValue` / `SetDevicePropValue` | Standard property access |
| `0x1010` | `InitiateCapture` | Standard capture trigger |
| `0xFC01` / `0xFC02` | `ENTER_SERVICE` / `EXIT_SERVICE` | Parameters `[0, 0, 0]`; `0x201E` also accepted on entry (verified live) |
| `0xFE01` / `0xFE02` | firmware version / model identification | Parameters `[0, capacity, 0]`, data buffer (verified live on D800 and D90) |
| `0xFE31` / `0xFD31` | `READ_MEM_BLOCK` / `WRITE_MEM_BLOCK` | Parameters `[offset_from_base, length, 0]`, chunked at `0x800` bytes (verified live on D80) |
| `0xFE34` / `0xFD34` | `READ_MEM_DIRECT` / `WRITE_MEM_DIRECT` | Parameters `[address, length, 0]`; unsupported on D80 (`0x2005`), unverified elsewhere |
| `0xFEB1` | set dump (FR-generation) | Unsupported on D80 (`0x2005`) |
| `0xFDB2` / `0xFEB2` | sub-controller command queue / result read | `FDB2` expects a 12-byte packet header (byte-swapped length; word at +4 == `0x200`) copied to `0x87DE3954` and forwarded to the H8S sub-controller; the reference Tmp19 command bytes (`0x41 0x55`…) are accepted as a queue but produce an all-zero result buffer on D80. Host data phases must be sent as separate kind-2 containers (transport fixed accordingly). |

The authoritative, growing list lives in `tools/opcodes.yaml`; capture decoding annotates records with names from it.

## Session flow

1. Enumerate USB devices with vendor ID `0x04B0`; load matching profile.
2. `GetDeviceInfo` (`0x1001`), then open session (`0x1002`, parameter 1) — order matters on this firmware family.
3. Enter service mode (`0xFC01`, parameters `[0, 0, 0]`).
4. Identify with `0xFE01`/`0xFE02` (parameters `[0, capacity, 0]`); verify profile/firmware before any write. The DeviceInfo dataset provides the same identity session-lessly and is the fallback where service identification is unavailable.
5. Read or write memory with `0xFE31`/`0xFD31` or `0xFE34`/`0xFD34` (parameter layouts to verify at T6).
6. Exit service mode, close session.

## Verification status

Verified live: USB descriptors and runtime endpoint discovery, wire framing, GetDeviceInfo → OpenSession sequencing, and `FC01`/`FC02` service entry/exit plus `FE01`/`FE02` identification on both the D800 and the D90 (parameter counts matter: exactly `[0,0,0]` for service entry, `[0, capacity, 0]` for identification). Still hypothetical: parameter layouts of the memory operations, per-model base pointers and block layouts.

Sources and their verification status are recorded in [RESEARCH.md](RESEARCH.md).
