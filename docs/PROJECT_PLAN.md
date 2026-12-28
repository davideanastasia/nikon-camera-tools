# Project Plan: Generic Rust Nikon Service Tool (Python for Discovery)

## 1. Goal & Scope

Build a cross-platform (macOS/Linux/Windows), **model-generic** open implementation of Nikon's service interface: read and write calibration/EEPROM data, serials, counters, error logs, AF shift and AF Fine-Tune calibration over USB — replacing the Windows-only, closed commercial service tools.

**Genericity rule (applies to all code):** the D800 is the first *profile*, not a special case in the code. No Rust source file may contain a model name, firmware version, USB PID, memory address, opcode parameter, range limit or error-code table tied to a specific body. All such data lives in external profile files under `profiles/` (e.g. `profiles/d800_1.11.toml`, `profiles/d90_*.toml`). Model-specific *behaviour* is permitted only as an explicitly named feature flag or customization module in the profile (e.g. `user_assisted_af = true`), never as a branch on a hardcoded model constant. The D800 may appear in test fixtures, docs and example profiles — not in the generic implementation.

**In scope (phase order):** device discovery → service-mode entry → read-only dumps → calibration data model → validated writes → feature parity.

**Explicitly out of scope:** firmware flashing over USB (not a documented Nikon service transport on these bodies), bypassing licensing, any use on hardware you don't own.

**Reference scope of features** (from commercial tools' Nikon support): read/write calibration data, body & sensor serial, shutter counters, flash counter, error log read/reset, AF shift, factory reset, region/language lock, plus AF Fine-Tune calibration. Prioritize the first five and AF calibration; treat the rest as later.

## Requirements

**Must-have (core purpose: pre-repair diagnostics — reading current camera values):**
- Read and report, per connected body: model, firmware version, serial number, lifetime shutter/release counter, release-class counters where distinguishable, error-event counter, and any decodable status stamps.
- All reads must be read-only and safe on any body the user values (no writes on the primary body; writes are a separate gated feature, never a prerequisite for diagnostics).
- Accurate live values (e.g. D800 shutter total comes from EEPROM `0x74`, not the stale periodic NEF EXIF tag).
- Work identically from CLI and GUI; per-model support driven by profiles so adding a body needs no code changes.

**Nice-to-have (post-repair / adjustment features):**
- AF Fine-Tune calibration (also requires external target/tripod/lighting).
- AF shift adjustment, calibration-data read/write, factory reset, region/language lock, error-log reset.
- These must never degrade the must-have read path, and every write feature requires donor-body validation, dry-run, backup, and read-back verification first.

**Explicitly out of scope:** firmware flashing over USB, bypassing licensing, use on hardware you don't own.

**Available test bodies:** D800 and D90. The D800 firmware is the first reverse-engineered profile; the D90 is the second profile and the cross-model validation target. Adding any other Nikon body should require only a new profile file (plus model-specific research where needed), not code changes.

**Minimum supported generation: D90-class (Expeed 2 generation) and newer.** Earlier bodies are out of scope and unsupported — including the D80 (investigated 2026-12-28, then dropped: its lifetime shutter total lives behind a different sub-controller packet dialect with no plain storage in B-firmware SDRAM, and it lacks the `FEB1`/`FE34` paths the supported families use). Research notes are retained in `docs/models/d80_1.11.md` for history; there is deliberately no `profiles/d80.toml`, so connecting a D80 reports "no matching profile" rather than guessing.

---

## 2. Known Technical Facts (verified, not guessed)

**General Nikon facts are shared by all profiles; per-model values (USB PIDs, addresses) are profile data.**

| Item | Value |
|---|---|
| USB vendor ID | `0x04B0` (Nikon) — product IDs are per-model profile data (D800 PTP mode: `0x042A`) |
| Interface | Class 6 (Imaging), SubClass 1 (Still Image Capture), Protocol 1 (PTP/PIMA 15740) |
| Endpoints | bulk IN `0x81`, bulk OUT `0x01`, interrupt IN `0x82` |
| Firmware | per-model/per-version profile data; first profile derived from `D800_0111.bin`, second from the D90 |
| `0x1001` | `GET_DEVICE_INFO` (MTP form; PTP standard is `0x0001`) |
| `0xFC01` | `MTP_NIKON_ENTER_SERVICE` — unlocks service ops |
| `0xFE01` / `0xFE02` | firmware version / model identification |
| `0xFE31` / `0xFD31` | `READ_MEM_BLOCK` / `WRITE_MEM_BLOCK` (base pointer + offset) |
| `0xFE34` / `0xFD34` | `READ_MEM_DIRECT` / `WRITE_MEM_DIRECT` (absolute address) |
| Reference implementation | `simeonpilgrim/nikon-firmware-tools` → `PTP Tools/` (C#), IDA plugins, firmware decode, emulator, Wireshark patches |
| Example address map (D7000) | `OC_Fx31_ptr = 0x8FF0942C`, `Set04Ram = 0x8F84C431`, `Set26 = 0x8F84C001` |

**Open question to resolve in Phase 1:** whether vendor opcodes (`0xFC01`, `0xFE34`, …) travel as PTP operation containers over the bulk pipe, or as MTP-style control-endpoint vendor requests. The camera enumerates as PTP (class 6/protocol 1), so bulk containers are the primary hypothesis; capture will confirm.

---

## 3. Architecture

```
┌───────────────────────────────────────────────────────────┐
│  nikon-cli  ⇄  nikon-gui (iced)                            │  two frontends,
│      both call the SAME commands — strict feature parity   │  built together
├───────────────────────────────────────────────────────────┤
│  nikon-app    shared action/command API + progress events,  │  frontend-agnostic
│               the single place every feature is defined     │
├───────────────────────────────────────────────────────────┤
│  nikon-service   session, ENTER_SERVICE, mem ops,          │  domain logic
│                  calibration structs, validation, backup   │
├───────────────────────────────────────────────────────────┤
│  nikon-models    data-driven profile registry: PIDs,      │  per-model DATA only
│                  addresses, checksums, block schemas,      │  (profiles/*.toml)
│                  feature flags (loaded at runtime)         │
├───────────────────────────────────────────────────────────┤
│  nikon-ptp-usb   rusb transport, bulk/event pipes,         │  I/O
│                  control-transfer fallback                 │
├───────────────────────────────────────────────────────────┤
│  nikon-ptp-core  PTP/MTP container codec, opcode enums,    │  pure, no I/O
│                  response codes, parameter layouts         │
└───────────────────────────────────────────────────────────┘
```

**Crates (Rust workspace):**
- `nikon-ptp-core` — pure codec, unit-testable with captured vectors
- `nikon-ptp-usb` — `rusb` device discovery, claim interface, open/close session, send/receive
- `nikon-models` — data-driven profile registry: a single generic `ModelProfile` struct (deserialized from `profiles/<model>_<firmware>.toml`) plus a `ProfileRegistry` that selects a profile from the USB PID + `FE01/FE02` identification. **No per-model Rust types.** Profile fields: USB PIDs, base pointers, named address ranges, block schemas, checksum specs, error-code tables, AF fine-tune range, feature flags such as `user_assisted_af`. Truly model-specific behaviour is an explicitly named module referenced by a profile flag, never a `match` on a model name.
- `nikon-service` — high-level operations, dry-run engine, checksum verification, backup/restore
- `nikon-app` — shared command layer: one `Command` enum (one variant per feature), typed `Progress`/`Result` events, and async `execute()` functions. Both frontends only render and dispatch — no feature logic lives in a frontend.
- `nikon-cli` — `clap`-based binary, a thin mapping of CLI subcommands → `nikon-app::Command`
- `nikon-gui` — **built alongside the CLI**, iced 0.14 (Elm-style `Program`/`Task` API; MSRV 1.88, edition 2024), mapping UI messages → the same `nikon-app::Command`

**Key crates:** `rusb`, `binrw` (binary structs), `thiserror`, `clap`, `serde`+`serde_json`+`toml`, `tracing`, `byteorder`, `crc32fast`/`crc`, `indicatif` (progress), `tokio` only if async GUI needed (core stays sync).

**Python discovery tooling (separate uv project in `tools/`):** managed with `uv` (`tools/pyproject.toml` + committed `tools/uv.lock`; use `uv run --directory tools …`, never bare `pip`/`python3`). Dependencies: `pyshark`/`tshark` CLI, `scapy` optional, `construct` for binary layouts, `pandas` for diffing, `capstone`/`unicorn` optional for firmware emulation.

---

## 4. Phase-by-Phase Plan

### Phase 0 — Safety & baseline (before any write)
1. **Baseline capture:** record current firmware A/B via SETUP menu, body serial, sensor serial, shutter count, AF fine-tune values, all custom settings (export to memory card).
2. **Full read-only backup** (once read ops work): dump all accessible memory regions to `backups/<serial>/<date>/`.
3. **Donor hardware:** use the D90 as the sacrificial cross-model test body where possible; never test writes on a body you rely on. Keep per-body `backups/<model>_<serial>/<date>/` isolated.
4. **Licensing review:** confirm terms of `nikon-firmware-tools` before copying decoded tables; if deriving from libgphoto2 (`ptp.c`/`usb.c`), honor LGPL (dynamic linking / attribution).
5. **Environment:** install Wireshark + USBPcap (Windows) for sniffing the official tool; `usbmon` on Linux; a Windows VM with USB passthrough if your host is macOS (USB capture on macOS is limited).

### Phase 1 — Python discovery toolkit (est. 1–2 weeks)
Deliverables in `tools/`:

| Script | Purpose |
|---|---|
| `capture_decode.py` | Parse pcapng/USBPcap → reconstruct PTP containers (32-byte header: `length u32, type u16, opcode u16, txid u32, params [u32;5]`), split cmd/data/resp/event, decode response codes (`0x2001 OK`, …) |
| `opcode_dict.py` | Maintain a growing `opcodes.yaml` mapping opcode → name → param layout → observed payload |
| `session_trace.py` | Print ordered transaction timeline of `ENTER_SERVICE` handshake and read/write sequences |
| `dump_diff.py` | Byte diff two memory dumps, annotate changed offsets and entropy |
| `firmware_scan.py` | Scan **any** supplied firmware `.bin` (`--firmware <path>`) for base pointers and opcode-handler table signatures; export candidates to a profile stub. First run: D800; second: D90 |
| `checksum_probe.py` | Find CRC/checksum fields by correlating block bytes across dumps |

**Activities:** run the official/service tool on the donor camera; capture: (a) discovery, (b) `ENTER_SERVICE`, (c) calibration read, (d) one calibration *write*, (e) AF shift, (f) error-log reset. Diff before/after to locate fields.

**Exit criteria:** `opcodes.yaml` contains the full request/response layouts for `FC01`, `FE01`, `FE02`, `FE31`, `FD31`, `FE34`, `FD34`, and you know which pipe they use.

### Phase 2 — Rust core & transport (est. 2–3 weeks)
- `nikon-ptp-core`: `PtpContainer { length, kind, opcode, tx_id, params, data }`, `encode`/`decode` with `binrw`; opcode enums; `PtpError`. Unit tests from Python-captured byte vectors.
- `nikon-ptp-usb`: enumerate `rusb` devices, filter VID/PID, detach kernel driver (Linux), claim interface 0, bulk IN/OUT with 1024-byte packets, interrupt IN for events. Implement `send_command(opcode, params, data) → response`. Add control-transfer path if capture shows MTP-style vendor requests.
- `nikon-service`: `open_session (0x0002)`, `get_device_info`, `enter_service`, `read_mem_direct(addr, len)`, `read_mem_block(base, offset, len)`, and the `write_*` counterparts gated behind a `unsafe-writes` Cargo feature.
- `nikon-models`: generic `ModelProfile` (deserialized from TOML) + `ProfileRegistry`. Firmware bytes, addresses, ranges and flags come only from profile files; the crate contains no model identifiers in code.

**Exit criteria:** `cargo run -p nikon-cli -- info` identifies the connected body *from `FE01/FE02` and the USB PID*, loads the matching profile, and prints model/firmware from that profile — verified on both the D800 and the D90. All calls traced at `debug` level.

### Phase 3 — Firmware analysis (parallel, est. 3–4 weeks)
- **First body (D800):** start from the published Ghidra 12.2 decompilation (hash verified), 28,914 functions; fall back to IDA with FR/Tx19a plugins and `.dfr` config only where decompilation is ambiguous.
- **Second body (D90):** repeat the same workflow on its firmware; no new code, only a new profile. Expect handler layouts to differ — the profile captures those differences.
- Locate the PTP dispatcher and the handlers for `0xFC01 / 0xFE31 / 0xFD31 / 0xFE34 / 0xFD34` in each firmware.
- Extract per-model base pointers and the addresses of `Set04`, `Set26`, EEPROM, serial, counters, error log, AF-shift tables.
- Use the repo's Java emulator to execute handler code offline and confirm buffer layouts.
- **Output:** `docs/models/<model>_<firmware>.md` and `profiles/<model>_<firmware>.toml` — data files only; no new Rust types per model.

### Phase 4 — Read-only validation (est. 1–2 weeks)
- Implement `dump --region <name> --out file.bin` and `dump --all`.
- Cross-validate: read the same region via (a) your Rust tool and (b) the C# `NikonDump` on Windows (or official tool) — byte-for-byte identical.
- Verify checksum fields with `checksum_probe.py` results.
- Round-trip test: dump → parse → re-serialize → compare bytes (no camera writes).

**Exit criteria:** reliable, repeatable dumps of every identified region; parser handles all checksums.

### Phase 5 — Calibration data model (est. 2–3 weeks)
Define `binrw` structs for each block with named fields, e.g.:
```rust
#[binrw]
struct CalibrationSet04 {
    magic: u32,
    body_serial: [u8; 8],
    sensor_serial: [u8; 8],
    shutter_count: u32,
    af_shift_um: i16,
    #[br(count = 32)] reserved: Vec<u8>,
    checksum: u32,
}
```
- Map fields by diffing dumps before/after known official-tool operations (AF shift, serial write, counter reset).
- Implement `validate()` (checksum + range checks) and `serialize()` with checksum recompute.
- Build `docs/calibration-schema.md`.

### Phase 6 — Write support, safety-first (est. 2–4 weeks)
- `write_mem_*` functions behind `unsafe-writes` feature.
- Mandatory safety chain in `nikon-service`:
  1. `verify_model_and_firmware()` before any write (`FE01/FE02`).
  2. `backup_region()` automatically to timestamped file.
  3. `dry-run` default: compute and display exactly what would change, write nothing.
  4. Address whitelist from `nikon-models` — reject unknown addresses/lengths.
  5. Checksum recompute + post-write read-back verification; rollback from backup if mismatch.
- Test only on donor body. Start with the least risky field (AF shift) and verify with the camera UI.

### Phase 7 — Feature parity (est. 4+ weeks)
Order by value/risk:
1. Read/write calibration blocks (core)
2. AF shift read/write
3. Shutter/flash counters
4. Error log read + reset
5. Body/sensor serial read/write (higher legal sensitivity — document)
6. Factory reset / region / language lock (last, highest risk)

Update: on the D90 the corpus decode (2026-12-28) established the EEPROM field semantics (shutter total `0x48` u32be, error-event counter `0x49`, event stamp `0x55–0x58`, obfuscated timestamp `0x60–0x63`) and proved **no plaintext error log exists** — a Tornado-style detailed log would require a proprietary code→text database keyed on encoded fields. Deliverable instead: read-only status fields (shutter total, error-event count, stamps) exposed via `info` and a future `status` command.

### Phase 8 — CLI + GUI in lockstep (est. 3–4 weeks)
Both frontends are built **together, feature by feature**. Rule: no `nikon-app::Command` variant ships until it has both a CLI subcommand and a GUI control.

Shared command set (each is one `Command` variant, with a matching CLI command and GUI view):
```
info                     → Info          |  "Device" page: model, firmware A/B, serial, connection state
service enter            → EnterService  |  toolbar button + service-mode badge
dump --all --out ...     → DumpAll       |  "Memory" page: region list + "Dump all" button + progress bar
cal show cal04           → CalShow       |  "Calibration" page: table of named fields and values
cal write ... --dry-run  → CalWrite      |  edit form + prominent "Dry run" toggle + confirmation dialog
af-shift --get / --set   → AfShiftGet/Set|  numeric field with get/set buttons
af-calibrate ...         → AfCalibrate   |  "AF Calibration" wizard: Target Setup → Calibrate → Result (post-MVP, §4.3)
errors --list / --reset  → ErrorsList/Reset | "Errors" page: log table + reset button (confirmation)
restore --from ...       → Restore       |  "Backups" page: backup list + restore button (confirmation)
```

- CLI is `clap`-based: a thin mapping of subcommands → `Command`, JSON output for scripting, human tables by default.
- GUI is **iced 0.14**: state + typed `Message` + `update`/`view`/`subscription`; long-running USB work runs as `Task`s so the UI never blocks, with `Progress` events driving status bars and logs. Most tutorials target the removed `Application` trait — use the current `Program` API.
- Both frontends consume the same `Progress` event stream, so logs/status are identical in CLI and GUI.

### Phase 9 — Tests, CI, docs, release (est. 2–3 weeks)
- **Unit tests:** container codec against captured vectors; checksum algorithms; struct round-trips.
- **Integration tests:** recorded-capture replay mode (fake transport) → no camera required in CI.
- **Parity test:** a test that enumerates every `nikon-app::Command` variant and asserts a CLI subcommand and a GUI control exist for it (`strum::IntoEnumIterator` + a GUI action registry). CI fails if a feature is added to only one frontend.
- **Genericity test:** a CI check that scans all `*.rs` sources for hardcoded model names/versions (e.g. `D800`, `d800`, `1.11`), USB PIDs, memory addresses and known per-model constants; only `profiles/`, `docs/`, test fixtures and explicitly named model-specific modules may contain them. CI fails if a model leaks into generic code.
- **GUI tests:** iced 0.14 headless/E2E testing (new in 0.14) drives `update()` with `Message`s against the fake transport and asserts rendered view state.
- **Hardware matrix:** D800/1.11 and D90 (both owned) — same binary and commands, different profiles. Optional D800E/D7000 as further control bodies. A test asserts the generic code compiles and the profile loader works with every `profiles/*.toml`.
- **CI:** GitHub Actions building Linux/macOS/Windows; `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`.
- **Docs:** README, protocol reference, memory map, calibration schema, safety warning, restoration guide.
- **Release:** choose license; binaries via `cargo dist`.

### Phase 10 — AF Fine-Tune calibration (post-MVP, est. 4–6 weeks)
Design and constraints in §4.3. Deliverables:
1. `nikon-app::AfCalibrate` command with CLI + iced GUI wizard (same parity rule as Phase 8).
2. Standard-PTP capture/property control and image download in `nikon-ptp-usb` (no service mode needed for the core flow).
3. User Assisted Mode: prompt + hotkey detection driven by the profile's `user_assisted_af` flag and menu-path fields; CLI prints the requested value and waits, GUI shows a modal with Continue. Works unchanged for any profile that sets the flag.
4. Image analysis module (target ROI detection, sharpness metric, outlier rejection, curve fit) with unit tests on a fixed image corpus.
5. Lens-profile chart, before/after crops, Accept/Reject, per-lens result storage (JSON).
6. Optional/experimental: write AF Fine-Tune through service memory once the field is decoded (dry-run + backup + read-back verification mandatory).
7. Optional later tests: AF Check, AF Consistency, Aperture Sharpness, MultiTest, Stabilisation, Dust.

**Exit criteria:** on **both** the D800 and the D90 with known lenses, the tool produces a stable value within ±1 of a repeated run and of a manual FoCal-style check; the fine-tune range and `user_assisted_af` flag come from the profile; Accept applies the value, Reject restores it.

---

## 4.1 Error log — what is known and what must be discovered

This is a headline feature but is **not yet implementable** from the information gathered so far. Everything model-specific discovered below (buffer address, record layout, code table) goes into that model's **profile**; the `binrw` record parser, CLI command and GUI page stay generic. Separating what we have from what we don't:

**Known:**
- The transport to reach it: `0xFC01 ENTER_SERVICE` then a read (`0xFE34` absolute or `0xFE31` base+offset). Tornado NKN advertises "Read Detailed Errors Log and Reset it" for the D800, so the data is reachable over the same service interface — even though we cannot sniff that product, the interface is the same one we implement ourselves.
- The **decoded report format** (from Tornado NKN's public Z6 sample — likely shared across models). Each record contains:
  - `Err NN: HHh` — index + error code (hex)
  - `Date Time: DD.MM.YYYY HH:MM:SS`
  - `Shutter Counter: N NNN`
  - `Detail:` — human-readable error name
  - `Cause:` — list of probable causes
  - CPU-domain prefixes used in descriptions: `MPU` (main CPU), `SUB` (sub CPU), `ICU` (Expeed image processor)
  - Sample D800-relevant entries: `07h` = "Shutter monitor initial position error", `06h` = "Shutter charge motor initial position error". This is the target output shape for our `--errors list` CLI command and the GUI "Errors" page.
- **A major shortcut:** `iampaulc/nikon-d800-firmware-tools` publishes a full Ghidra 12.2 C decompilation (28,914 functions) plus 3-table XOR decrypt and CRC-16 re-signing for `D800_0111.bin`. **Verified locally:** `shasum -a 256 D800_0111.bin` = `fc1273aafd9787a665f662224e4b1aa1e0ff12a5af7befb1e3ec5cd112f6f0ab` — exactly the hash in that repo's README. So the decompiled C corresponds bit-for-bit to our firmware file. Modules: `a630m011100.bin` (A/MPU) and `b630111b.bin` (B/SUB).

**Missing (discovery work):**
- For **each model**: the error-log buffer address, size, and which CPU's memory holds it (A/MPU vs B/SUB). First profile: D800; second: D90.
- The raw record structure: field widths, endianness, timestamp encoding, ring-buffer head/tail, and how deleted/empty slots are marked (may be shared; express commonality in code, differences in profile fields).
- The error-code → detail/cause text table **per model** (the Z6 table cannot be assumed identical — nor the D800 table to apply to the D90).
- The service handler that reads/clears the log (we implement the read ourselves, so no third-party opcode capture is needed).

**Discovery steps (replace sniffing; add to Phase 1 and 3):**
1. **Mine the decompiled C.** Grep both decompiled modules for the error strings ("Shutter monitor initial position error", "Shutter charge motor initial position error", "ERR", date/time format strings). Follow xrefs to find the logging function, the buffer it writes to, and the code→text/cause tables. Use `open-camera-firmware.mjs unpack` if you need the raw decrypted modules.
2. **Derive addresses from code, not from traffic.** The logging function's store instructions give the buffer address and record stride; the read/clear service handler gives the exact `FE34`/`FE31` parameters and the reset write.
3. **Differential dumps with our own tool.** Once `FE34` reads work, dump RAM/EEPROM ranges around the candidate address on a donor body. Trigger a real error (e.g. battery removal during shutter operation — one of the documented causes of code `07h`), dump again, and diff to identify changed records, ring-buffer head/tail, and empty-slot markers. The shutter counter inside records is a strong search key: its value should match the camera's displayed count.
4. **Cross-check** each model's service manual and the Nikon Hacker wiki (`wiki/cameras/`, firmware address maps) for error-code definitions; the repo's `firmware decode` tool has per-model string dumpers to adapt.
5. Deliver `docs/models/<model>-error-codes.md` + a profile field per model, and a single generic `binrw` `ErrorRecord` struct; only then enable `nikon-app::ErrorsList` / `ErrorsReset` in both frontends.

**Rule:** no error-log feature ships in CLI or GUI until the raw records have been decoded and verified against a camera whose known errors are documented.

**Optional (later stage) — dormant-capability survey:** after the MVP, decrypt/unpack the firmware with `open-camera-firmware.mjs`, extract strings, and cross-reference them against the decompiled C (section 3) to look for feature strings/tables present in the binary but unreachable from the shipping menus (e.g. Live View RAW, extended video modes, region/language locks). Nikon Hacker found this kind of dormant code in the D7000; no D800-specific evidence exists yet. **Not on the critical path — do not start until the CLI/GUI and error log are working.**

---

## 4.3 AF Fine-Tune calibration (FoCal-style) — design

**Two different AF features — do not conflate:**
- **AF Shift** (already Phase 7 #2): changes the AF sensor module alignment in firmware calibration data — a *service-level* adjustment, one value per body.
- **AF Fine-Tune calibration** (new): finds the best per-lens AF Fine-Tune value by shooting a test target at multiple adjustment values and measuring sharpness — a *consumer-level* feature (Reikan FoCal). This section covers the latter.

**Verified per-model constraint (profile flag):** Nikon bodies including the D800 do **not** allow software to change AF Fine-Tune over USB. FoCal therefore uses **User Assisted Mode**: it computes the next value, asks the user to set it in `MENU → SETUP → AF fine-tune → Saved value`, then resumes when the user half-presses the shutter and turns the aperture/shutter dial one click (FoCal's "camera hotkey" — it detects the property change, waits, restores the setting, continues). Our implementation supports this generically via a profile flag `user_assisted_af = true` (plus per-model menu path and fine-tune range fields) — **not** by checking the model name in code. The D90's capability must be determined similarly and recorded in its profile.

**Potential advantage from this project:** once Phase 5 has located the AF Fine-Tune field in `Set04`/EEPROM, our service-mode write (`FD34`/`FD31`) *might* let us set the value directly, making calibration fully automatic — beyond FoCal. Treat as **optional/experimental** behind the same dry-run + backup + verification gates; never the default.

**Algorithm to replicate (from FoCal's public documentation):**
1. **Target Setup:** camera on solid-floor tripod, target fixed to wall at lens height, distance appropriate to focal length (calibrate at "far" distance — near infinity the required value stabilises), good even lighting, battery OK. Use live view to align. Expose checks as pass/fail with advice.
2. **Calibration:** range and step size come from the profile (D800 profile: −20…+20; D90 to be determined); sample extremes and midpoint first, then refine; take several shots per value to reject random shot-to-shot error; download each image; analyse sharpness in the target ROI; build a lens profile (sharpness vs value) and fit a peak/lens model to pick the best value.
3. **Result:** show chosen value with before/after target crops and a quality metric, with Accept/Reject (reject restores the old value). Store result per camera+lens.
4. **Optional later tests:** AF Check (compare viewfinder AF against a Live View/peak-search reference), AF Consistency, Aperture Sharpness, MultiTest (focus shift vs aperture), Stabilisation Test, Dust Analysis. Implement core calibration first.

**Implementation notes:**
- Use standard PTP for capture/property control (`0x0015 GetDevicePropDesc`, `0x0016 GetDevicePropValue`, `0x0017 SetDevicePropValue`, `0x001D InitiateCapture` / vendor equivalents) plus image download via `GetObjectHandles`/`GetObject` — all inside `nikon-ptp-usb`/`nikon-service`, no service mode required for the core flow.
- Image analysis in Rust: decode NEF/JPEG (crates `image`, `rawloader`/`libraw` bindings, or `opencv` if acceptable), locate the target ROI, compute a sharpness metric (e.g. variance of Laplacian or contrast energy), reject outliers, fit a curve (`nalgebra`/`ndarray`). Start with JPEG previews for speed.
- Do **not** copy FoCal's target artwork or proprietary model constants — use a documented generic high-contrast chart and our own fitting; the published workflow is the reference, not their code or assets.
- Camera hotkey detection = poll `GetDevicePropValue` for aperture/shutter changes while waiting for the user.
- All long-running capture/analysis runs as iced `Task`s with `Progress` events; the CLI prints the requested value and waits for Enter.

---

## 5. Risk Register

| Risk | Mitigation |
|---|---|
| Bricking camera / corrupting calibration | Donor body, auto-backup, dry-run default, address whitelist, post-write verify + rollback |
| Firmware mismatch (wrong addresses) | `FE01/FE02` check before every session; per-firmware model structs |
| Losing baseline data | Phase 0 backups + read-only dumps before any write |
| Driver conflicts (macOS/Windows) | libusb/WinUSB via Zadig; detach kernel driver on Linux; document setup per OS |
| Licensing of reused RE tables | Audit before shipping; attribute; dynamic-link LGPL code |
| Vendor command layout wrong | Phase 1 capture is the source of truth; no writes until decoded |
| AF calibration gives an unstable/wrong value | Fixed test corpus for analysis unit tests; repeat-run stability gate; user-assisted by default; never auto-write via service memory without read-back verification |
| FoCal IP / target artwork | Replicate only the published workflow; use a generic chart and our own sharpness model; no copied assets or constants |

---

## 6. Rough Timeline (solo, part-time)

| Phase | Estimate |
|---|---|
| 0–1 (safety + Python discovery) | 2–3 weeks |
| 2 (Rust core/transport) | 2–3 weeks |
| 3–4 (firmware analysis + read validation) | 4–6 weeks |
| 5 (calibration model) | 2–3 weeks |
| 6 (writes) | 2–4 weeks |
| 7 (service features) | 4+ weeks |
| 8 (CLI + GUI in lockstep) | 3–4 weeks |
| 9 (tests/docs/CI/release) | 2–3 weeks |
| 10 (AF Fine-Tune calibration, post-MVP) | 4–6 weeks |

**Total:** ~5–7 months to MVP, plus ~1–2 months for Phase 10. The GUI is part of the deliverable, not optional; the shared `nikon-app` layer keeps the parity cost modest.

---

## 7. Definition of Done (MVP)

`info`, `service enter`, `dump --all`, `cal show`, and a verified `cal write ... --dry-run` work **on both the D800 and the D90, with the same binary and only different profiles**, on macOS, Linux and Windows **from both the CLI and the iced GUI**; dumps are byte-identical to the reference tool; every write path has backup, whitelist, and post-write verification; the parity test and the genericity test pass; all per-model decoding documentation is in `docs/models/`.

---

## 8. Prior art, cost and licensing (web survey)

**Conclusion: there is essentially one turnkey product in this exact category for Nikon — Tornado NKN — and it is closed-source, Windows-only, time-limited, and its EULA forbids reverse engineering.** Everything else is a read-only counter viewer, a consumer AF tool, an official service-only utility, or an open-source PTP building block without service-mode features. Our project fills a genuine gap and must be built independently (clean-room) from the firmware and public protocol knowledge — **not** from Tornado NKN.

### Commercial service tools

| Product | Scope (relevant to us) | Platform | Cost | License terms |
|---|---|---|---|---|
| **Tornado NKN** | Read/write calibration, body & sensor serial, shutter/total/flash counters, **detailed error log read + reset**, AF shift, factory reset, region/language lock, EEPROM/flash read, firmware up/downgrade. D800/D800E supported. | Windows Vista–11/Server; online activation required; telemetry; macOS only via Parallels/VM | **$40 / 5 days**, **$150 / 30 days**; one-time charge (not a subscription), 1 user / 1 PC, no refunds | Proprietary EULA: licensed, not sold; non-exclusive, non-transferable, up to 2 concurrent instances; **no commercial use without separate agreement**; **no reverse engineering/decompilation** except where law permits; no distribution/sublicensing; Russian law, exclusive Russian jurisdiction |
| **Tornado SCF** | Free read-only subset: shutter/mirror counters, flash-fire count (Nikon), errors count (Canon only), serial (Canon), firmware update (Canon). D800 supported. | Windows; online-only; telemetry | **$0** (freeware, requires email/Paddle checkout) | Proprietary freeware; no source |
| **Tornado EOS** | Canon equivalent of NKN — confirms the vendor's time-limited licensing model | Windows | $40 / 5 days, $150 / 30 days | Same EULA family |
| **Nikon official service software** | The real reference tool exists inside authorised service centres; not offered to end users. Nikon instead sells factory maintenance packages (e.g. Nikon USA Basic $56.99, Standard $79.99, Premium $96.99; Nikon Canada from $39/$129) and a limited Self Service Repair programme (service manuals/parts for selected products, not the D800). | Windows, service centre only | Not sold / no public price | Proprietary, internal use only — not a licensing option for us |
| **SPT Service Adjustment Software** | Canon-only service adjustment (error codes, shutter/mirror count, AF/AE/shutter calibration) | Windows | Price not published on site | Proprietary |
| **Reikan FoCal** | Consumer AF calibration via ordinary PTP; D800 supported but **AF fine-tune cannot be set over USB** (user-assisted). Not a service tool. | Windows + macOS | FoCal Pro **£69.95 / $99.95**, 12 months updates & support | Proprietary commercial |

### Open-source building blocks (none provide service/calibration)

| Project | License | Relevance |
|---|---|---|
| `libgphoto2` / `gphoto2` | LGPL (library) / GPL (CLI) | D800 capture, liveview, config — no service mode, no EEPROM/memory ops |
| `nickel110/libptp2` | GPL-3.0 | Basic PTP ops (`ptpcam`); no service mode |
| `Ekrynox/Nikon-Ekrynox-SDK` | MIT | C++/C# replacement for Nikon remote SDK, Windows WPD; remote control only |
| `Tauber01/ZENCHE` | MIT | Cross-platform (macOS/Windows/Android/iOS) camera control & transfer, 50 Nikon/Sony/Canon profiles; no service functions |
| `mmattes/ptpip` | Apache-2.0 | PTP/IP over TCP for Python; transport layer only |
| `afkal/nikon-camera-controller` | CC-BY-NC-4.0 | gPhoto2-based control/capture; non-commercial |
| `Debugzzz/NiConn_DEMO` | PolyForm Noncommercial 1.0.0 | PTP/IP research/demo; non-commercial only |
| `simeonpilgrim/nikon-firmware-tools` | **No license file detected (all rights reserved)** | Closest open implementation of service-mode memory R/W (`NikonDump`, `NikonFlags`, `CameraModels`, opcodes `FC01/FE31/FD31/FE34/FD34`) — **research reference only; do not copy code or tables** |
| `iampaulc/nikon-d800-firmware-tools` | **No license file detected (all rights reserved)** | Full Ghidra decompilation of our exact `D800_0111.bin` — **research reference only; do not copy code** |

**Implications for this project:**
1. Our implementation must be derived from the firmware and our own measurements, not from Tornado NKN (its EULA forbids RE) or from unlicensed repos (no license = no reuse rights).
2. The only legal open-source code we may link/copy is permissively or copyleft-licensed material (e.g. LGPL libgphoto2 transport ideas, MIT SDKs) with attribution and license compliance.
3. If we ever distribute commercially, note Tornado's EULA prohibits commercial use of *their* software — our independent implementation is unaffected, but avoid any appearance of derived code.
4. The commercial price points ($40/short, $150/month) validate the value of a free cross-platform alternative.
