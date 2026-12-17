# Architecture

## Crate graph

```
nikon-ptp-core   pure PTP/MTP container codec, opcodes, Transport trait
       ↓
nikon-ptp-usb    libusb transport, device discovery, bulk IN/OUT, events
       ↓
nikon-service    sessions, ENTER_SERVICE, memory read/write, validation, backup
       ↓
nikon-app        Command enum, Progress events, shared execute()
       ↓        ↘
nikon-cli        nikon-gui (iced)
```

`nikon-models` is a sibling data layer used by `nikon-app`: it loads TOML profiles and selects one from USB PID plus `FE01/FE02` identification. Dependencies never point upward.

## Layers

- **Core** — no I/O. `PtpHeader`/`PtpContainer` encode/decode, opcode constants, response codes, `Transport` trait. Unit-testable with captured byte vectors.
- **Transport** — `rusb` device discovery filtered by the Nikon vendor ID only. Product IDs come from profiles. Claims interface 0, bulk OUT `0x01`, bulk IN `0x81`, interrupt IN `0x82` for events.
- **Service** — generic operations over `Transport`: identify, enter service mode, read/write memory by absolute address or base+offset. Writes are gated behind the `unsafe-writes` feature.
- **Models** — `ModelProfile` deserialized from `profiles/*.toml`. One generic Rust type; no per-model Rust definitions.
- **App** — one `Command` enum variant per feature (also used as the clap subcommand enum), typed `Progress` events, `execute()`. Both frontends dispatch through it.
- **Frontends** — CLI and iced GUI are thin renderers with no feature logic. Strict parity: a new `Command` variant must have both a CLI mapping and a GUI control.

## Genericity rule

No Rust source file may contain a model name, firmware version, USB product ID, memory address, opcode parameter, range limit or error-code table tied to a specific body. Such data lives in `profiles/<model>_<firmware>.toml`, test fixtures, or `docs/`. Model-specific behaviour is expressed as named feature flags in the profile (for example `user_assisted_af`), never as a branch on a hardcoded model constant. `tools/check_genericity.py` enforces this in CI.

## Data flow

1. Frontend builds a `Command`; `App::execute` resolves the connected body to a profile.
2. `ServiceSession` opens a `PtpSession`, identifies the camera, optionally enters service mode.
3. Requests are PTP containers sent over bulk OUT; responses are decoded from bulk IN and matched by transaction ID.
4. Results and `Progress` events flow back to the frontend; writes additionally create a timestamped backup and perform read-back verification.

## Safety architecture

Dry-run is the default for every write path. Writes require: profile/firmware verification, address whitelist from the profile, automatic backup, checksum recomputation, post-write read-back and rollback. See [SAFETY.md](SAFETY.md).
