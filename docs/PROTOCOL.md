# Protocol reference

## Transport

Nikon bodies in PTP mode enumerate with USB vendor ID `0x04B0`, interface class 6 (Imaging), subclass 1 (Still Image Capture), protocol 1 (PTP/PIMA 15740). Endpoint addresses vary per model (bulk OUT is `0x01` on the D800 but `0x02` on the D90; bulk IN `0x81`; interrupt IN `0x82`/`0x83`) — the transport discovers them from descriptors at runtime and must never hardcode them. Product IDs are per-model profile data: D800 `0x042A`, D90 `0x0421` (verified from public camera tables and live enumeration).

**Open question:** whether Nikon vendor operations travel as PTP operation containers over the bulk pipe (current hypothesis, because the interface is class 6/protocol 1) or as MTP-style control-endpoint vendor requests. The Python capture decoder exists to settle this from captures; no write path is enabled until it is resolved. Live result so far (D90): vendor identification opcodes `0xFE01`/`0xFE02` return OperationNotSupported and `0xFC01` returns ParameterNotSupported with no parameters — see `docs/models/d90_1.01.md`.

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

**Wire framing (verified live on a D90):** response and data containers use bare 12-byte headers (length/kind/opcode/transaction-id); responses carry any parameters inline after that header. Command containers padded to 32 bytes are accepted by the camera. Decoders in Rust and Python implement this kind-aware framing.

## Opcodes

| Opcode | Name | Purpose |
|---|---|---|
| `0x1001` | `GetDeviceInfo` | Device info dataset (also the pre-session handshake) |
| `0x1002` / `0x1003` | `OpenSession` / `CloseSession` | Session lifecycle; note the `0x1000` numbering series |
| `0x1014` / `0x1015` / `0x1016` | `GetDevicePropDesc` / `GetDevicePropValue` / `SetDevicePropValue` | Standard property access |
| `0x1010` | `InitiateCapture` | Standard capture trigger |
| `0xFC01` / `0xFC02` | `ENTER_SERVICE` / `EXIT_SERVICE` | Parameters `[0, 0, 0]`; `0x201E` also accepted on entry (verified live) |
| `0xFE01` / `0xFE02` | firmware version / model identification | Parameters `[0, capacity, 0]`, 128-byte data buffer (verified live on D800; unsupported on D90) |
| `0xFE31` / `0xFD31` | `READ_MEM_BLOCK` / `WRITE_MEM_BLOCK` | Access via base pointer + offset |
| `0xFE34` / `0xFD34` | `READ_MEM_DIRECT` / `WRITE_MEM_DIRECT` | Access via absolute address |

The authoritative, growing list lives in `tools/opcodes.yaml`; capture decoding annotates records with names from it.

## Session flow

1. Enumerate USB devices with vendor ID `0x04B0`; load matching profile.
2. `GetDeviceInfo` (`0x1001`), then open session (`0x1002`, parameter 1) — order matters on this firmware family.
3. Enter service mode (`0xFC01`, parameters `[0, 0, 0]`).
4. Identify with `0xFE01`/`0xFE02` (parameters `[0, capacity, 0]`) where supported; verify profile/firmware before any write. Bodies without these opcodes report identity via the DeviceInfo dataset instead.
5. Read or write memory with `0xFE31`/`0xFD31` or `0xFE34`/`0xFD34` (parameter layouts to verify at T6).
6. Exit service mode, close session.

## Verification status

Verified live: USB descriptors and runtime endpoint discovery, wire framing, GetDeviceInfo → OpenSession sequencing, `FC01`/`FC02` service entry/exit and `FE01`/`FE02` identification on the D800 (and their absence on the D90). Still hypothetical: parameter layouts of the memory operations, per-model base pointers and block layouts.

Sources and their verification status are recorded in [RESEARCH.md](RESEARCH.md).
