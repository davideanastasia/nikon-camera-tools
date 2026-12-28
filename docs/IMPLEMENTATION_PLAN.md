# Implementation plan

This is the executable companion to [PROJECT_PLAN.md](PROJECT_PLAN.md). Tasks are ordered; each has concrete file targets, verification and an exit criterion.

## Decisions locked

- `PROJECT_PLAN.md` lives here; this document is task-level only.
- `docs/` now contains architecture, protocol, profile-format, safety, research and decisions references. Per-model docs stay as placeholders until profiles are derived.
- First coding target: the Python capture decoder, run exclusively with `uv`.
- Available assets: D90 firmware binary, D800/D90 service manuals. No Windows USB-capture VM, no AF test target yet.

## T0 — Documentation setup

Create the files listed in `docs/README.md`, move the old plan into `docs/`, verify links. No code changes.

## T1 — Python capture decoder (first coding task)

Under `tools/` (uv project):

1. Add `pytest` and `pyyaml` to `tools/pyproject.toml`; keep `tools/uv.lock` committed.
2. `tools/capture_decode.py`:
   - Accept `--capture <pcapng|USBPcap>` or `--fixture <json>`.
   - Convert captures to JSON with `tshark -T json`; extract USB bulk transfers on endpoints `0x81` (IN) and `0x01` (OUT). Tolerantly locate endpoint/data fields in nested tshark layers.
   - Reconstruct PTP containers: 32-byte header `length u32, kind u16, opcode u16, transaction_id u32, params [u32;5]`, then data up to `length`. Accumulate partial transfers per endpoint.
   - Emit JSONL records: `seq`, `ts`, `direction`, `endpoint`, `kind`, `opcode`, `opcode_name`, `txid`, `params`, `data_hex`, `data_len`, and `request_seq` for correlated data/responses (matched by transaction ID).
3. `tools/opcodes.yaml`: known opcodes with names and parameter layouts, including vendor operations.
4. `tools/session_trace.py`: print an ordered human-readable transaction timeline from the JSONL.
5. `tools/tests/test_capture_decode.py`: synthetic transfer fixtures (no hardware) covering `ENTER_SERVICE → READ_MEM_DIRECT → response`, partial transfers and malformed containers.

**Exit:** `uv run --frozen --directory tools pytest` passes; decoder emits correct JSONL for the synthetic capture.

## T2 — Discovery scripts

- `tools/dump_diff.py`: annotated byte diff of two dumps.
- `tools/firmware_scan.py --firmware <path>`: scan D800 first, then D90; emit candidate base pointers/handler signatures as a profile stub.
- `tools/checksum_probe.py`: correlate block bytes across dumps to find checksum fields.

**Exit:** scanning `D800_0111.bin` yields a candidate address report.

**Status:** done. `firmware_scan.py` has been run on all bodies (D800 container is XOR-encrypted, so its decrypted modules were scanned; see `docs/models/d800_1.11.md`). `dump_diff.py` and `checksum_probe.py` are implemented with tests. The scanner now also detects stride-8 BE PTP operation tables (`[id u16][zero u16][handler VA u32]`, anchored on `FC01`): validated live results are D80 B at file `0x9B624` (38 entries) and the D90 image at file `0x21281E` (74 entries); the D800 B image uses a different layout (no stride-8 table — Ghidra analysis required, tracked under T4/T6). Dispatcher-level address confirmation (base pointers, named regions) continues under T4/T6.

## T3 — Rust core/transport hardening

Variable parameter-count handling in `PtpContainer::new`, response-code mapping, multi-read bulk data phase, expanded fake-transport tests.

**Exit:** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass.

**Status:** done. `PtpContainer::with_params`/`command` validate parameter counts (max 5, zeros preserved); `ResponseCode` maps all standard response codes plus vendor passthrough; `decode_partial` + `ContainerStream` + `ResponseAssembler` handle split/coalesced bulk reads and merge data phases before the response; USB reads loop until the matching response (64 MiB guard) and writes loop over partial writes. `nikon-service` maps non-OK responses to typed `Rejected(ResponseCode)`; fake-transport tests record requests and cover rejections and vendor codes. 15 Rust tests pass.

## T4 — Profile registry and genericity

Validate TOML on load; select profile by USB PID + `FE01/FE02`; derive the D90 profile from its firmware and service manual; extend the genericity check for new constants.

**Exit:** both profiles load; no model token appears in `*.rs`.

**Status:** mostly done. TOML loads now validate profiles (non-empty model/firmware, duplicate-PID and AF-range checks, unknown fields rejected). `find_by_pid_and_identity()` normalizes reported identity (`NIKON `/`Ver.` prefixes, case, NUL padding) and returns `Exact` only when PID + model + firmware all agree; PID-only matches carry warnings and `allows_writes() == false` (warn for reads now, hard-fail before writes at T8). `nikon-app::info()` annotates detected devices with their match confidence. The genericity check now also covers the second body's PID/firmware constants. The D90 service manual was extracted (219 pp.): Nikon shipped a Windows adjustment program with EEPROM1/2/3 backup and AF accuracy adjustment — see `docs/models/d90_1.01.md`. **Remaining:** live `FE01/FE02` capture done for both bodies (2026-12-28). D800: service identification works with `FC01 [0,0,0]` then `FE01/FE02 [0, 0x80, 0]` (returns `111b` / `D800 `); D90: same sequence works (`100i` / `D90 `) — earlier unsupported results were wrong parameter counts. Its live `info` shows PID-only match because the connected body runs firmware 1.00 vs the 1.01 profile. Endpoint discovery from descriptors, `set_active_configuration`, GetDeviceInfo-before-OpenSession sequencing, compact command encoding and stall recovery were all required and are now in the transport. Still pending: D90/D800 addresses (dispatchers still unlocated).

## T5 — CLI/GUI info parity

Implement `Info` through `nikon-app` for both frontends; add the command-enumeration parity test.

**Exit:** `nikon-cli info` and the GUI Refresh button list identical devices/profiles.

**Status:** done. `nikon-ptp-core` gained a `DeviceInfo` dataset parser; `nikon-app::info()` now opens a session per device, reads DeviceInfo identity (model/version/serial), and reports exact vs PID-only match confidence (falling back to PID-only with a warning when probing fails). The GUI loads profiles from `profiles/` like the CLI and dispatches through `execute(Command::Info)`. Parity is enforced by tests in both binary crates (GUI registry covers every `Command` variant; CLI subcommand count equals variant count). Per the parity rule, `Command` currently contains only implemented variants (`Info`); future feature variants will be added together with both frontends. Live smoke test passed 2026-12-28 on the D800: `info` reads DeviceInfo (`model="D800" version="V1.11"`) and reports `match Exact` against the 1.11 profile. Two parser fixes were needed from the real dataset: the header has no second version u16, and Nikon arrays carry an uncounted leading zero entry (handled while remaining compatible with standard datasets).

## T6 — Read-only validation

Wire `identify`, `enter_service`, `read_mem_direct`, `read_mem_block` with profile addresses; `dump --all` into `backups/<model>_<serial>/<date>/`.

**Exit:** identical dumps on repeated reads on both bodies.

**Status:** partially done (D90; D80 dropped — see below). Service reads now use the verified shapes: `FE31 [offset, len, 0]` chunked at `0x800`, `FE34 [addr, len, 0]`. On the D80, `FE34` and `FEB1` return OperationNotSupported while `FE31` reads work; offset 0 yields a stable 128-byte block (identical FNV-1a across runs). New `Command::DumpAll` (CLI `dump-all` + GUI button, parity-tested) writes profile regions to `backups/<model>_<serial>/<timestamp>/<region>.bin`. Legacy XOR decryption of the D80 B firmware was a dead end — `BD800111.bin` is plaintext (VA = file offset + `0x40000`); the MIT-licensed [nikon-d80-firmware-lab](https://github.com/janibert1/nikon-d80-firmware-lab) provides FR80 disassembly tooling and the SDRAM/flash-journal memory map, and the PTP table sits at file `0x9B624`. Remaining: dispatcher analysis to confirm addresses (Set04, EEPROM map, error log) — see `docs/models/d80_1.11.md`. Update: on the D90 the lifetime shutter total was located in sub-controller EEPROM (offset `0x48`, u32be) via the `FDB2/FEB2` suspend+read sequence, EXIF-cross-validated (36666→36667), and wired into service `read_shutter_count()` + profile `shutter_count_address` + `info` output in both frontends. **Scope change (2026-12-28):** the D80 is below the minimum supported generation (D90-class / Expeed 2 and newer) and was dropped — `profiles/d80.toml` removed; research retained in `docs/models/d80_1.11.md`.

## T7 — Calibration data model

`binrw` structs generated from profile block schemas; checksum verification; parse/serialize round-trip tests.

**Exit:** dump → parse → serialize → byte-identical.

## T8 — Writes, safety-first

`unsafe-writes` feature; model/firmware check; automatic backup; dry-run default; address whitelist; post-write read-back and rollback.

**Exit:** verified single-field write to the donor body.

## T9 — Service features

Counters, AF shift, error log (after decoding from firmware + manuals), serials, factory reset/region last. Each feature ships in CLI and GUI together.

**Exit:** feature matrix matches Phase 7 of the project plan.

## T10 — CI, tests, release

Headless iced tests, recorded-capture replay transport, cross-platform CI, license and release packaging.

**Exit:** Definition of Done in the project plan is met.

## T11 — AF Fine-Tune calibration (post-MVP)

Python sharpness/ROI/curve-fit prototype on a fixed image corpus, then a Rust implementation using profile-driven `user_assisted_af`, range and menu path; Accept/Reject and per-lens result storage. Requires a target, tripod and lighting.

**Exit:** stable ±1 repeated-run result on both bodies.

## Open items

- Firmware and service manuals stay outside git (assumed; confirm if different).
- AF target/lighting and a USB-capture VM are prerequisites for T11 and any traffic sniffing; error-log discovery deliberately uses firmware analysis instead.
- License decided: dual MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`, SPDX headers on all sources).
