# Protocol reference

## Transport

Nikon bodies in PTP mode enumerate with USB vendor ID `0x04B0`, interface class 6 (Imaging), subclass 1 (Still Image Capture), protocol 1 (PTP/PIMA 15740). Known endpoints: bulk IN `0x81`, bulk OUT `0x01`, interrupt IN `0x82`. Product IDs are per-model profile data: D800 `0x042A`, D90 `0x0421` (verified from public camera tables).

**Open question:** whether Nikon vendor operations travel as PTP operation containers over the bulk pipe (current hypothesis, because the interface is class 6/protocol 1) or as MTP-style control-endpoint vendor requests. The Python capture decoder exists to settle this from captures; no write path is enabled until it is resolved.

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

## Opcodes

| Opcode | Name | Purpose |
|---|---|---|
| `0x0001` | `GetDeviceInfo` | Standard PTP discovery |
| `0x0002` / `0x0003` | `OpenSession` / `CloseSession` | Session lifecycle |
| `0x0015` / `0x0016` / `0x0017` | `GetDevicePropDesc` / `GetDevicePropValue` / `SetDevicePropValue` | Standard property access |
| `0x001D` | `InitiateCapture` | Standard capture trigger |
| `0x1001` | `GET_DEVICE_INFO` | MTP-form device info used by the reference tools |
| `0xFC01` | `MTP_NIKON_ENTER_SERVICE` | Unlocks Nikon service operations |
| `0xFE01` / `0xFE02` | firmware version / model identification | Profile selection |
| `0xFE31` / `0xFD31` | `READ_MEM_BLOCK` / `WRITE_MEM_BLOCK` | Access via base pointer + offset |
| `0xFE34` / `0xFD34` | `READ_MEM_DIRECT` / `WRITE_MEM_DIRECT` | Access via absolute address |

The authoritative, growing list lives in `tools/opcodes.yaml`; capture decoding annotates records with names from it.

## Session flow

1. Enumerate USB devices with vendor ID `0x04B0`; load matching profile.
2. Open session (`0x0002`).
3. Identify with `0xFE01`/`0xFE02`; verify profile/firmware before any write.
4. `0xFC01` to enter service mode when a protected region is needed.
5. Read or write memory with `0xFE31`/`0xFD31` or `0xFE34`/`0xFD34`.
6. Close session.

## Verification status

Verified from public sources: USB descriptors, container layout, opcode numbers, PTP class enumeration. Hypothesis pending capture: exact transport path for vendor opcodes, parameter layouts of the memory operations, per-model base pointers and block layouts.

Sources and their verification status are recorded in [RESEARCH.md](RESEARCH.md).
